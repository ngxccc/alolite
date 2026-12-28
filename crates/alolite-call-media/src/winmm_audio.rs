//! Windows `winmm` (`waveIn`/`waveOut`) 16 kHz mono s16le audio capture,
//! playback, and device enumeration for 1-1 calls and mic tests.

use std::ffi::c_void;

use anyhow::Result;

use super::audio_backend::{
    disambiguate_device_names, AudioDeviceInfo, AudioDeviceKind, AudioDeviceList,
};
use super::{CHANNELS, FRAME_SAMPLES, SAMPLE_RATE_HZ};

const NUM_BUFS: usize = 4;
const FRAME_BYTES: usize = FRAME_SAMPLES * std::mem::size_of::<i16>();

const MMSYSERR_NOERROR: u32 = 0;
const WAVE_MAPPER: u32 = u32::MAX;
const WAVE_FORMAT_PCM: u16 = 1;
const CALLBACK_EVENT: u32 = 0x0005_0000;
const WHDR_DONE: u32 = 0x0000_0001;
const WHDR_PREPARED: u32 = 0x0000_0002;
const WAIT_OBJECT_0: u32 = 0;
const WAIT_TIMEOUT: u32 = 0x0000_0102;

#[repr(C)]
#[derive(Clone, Copy)]
struct WaveFormatEx {
    w_format_tag: u16,
    n_channels: u16,
    n_samples_per_sec: u32,
    n_avg_bytes_per_sec: u32,
    n_block_align: u16,
    w_bits_per_sample: u16,
    cb_size: u16,
}

#[repr(C)]
struct WaveHdr {
    lp_data: *mut u8,
    dw_buffer_length: u32,
    dw_bytes_recorded: u32,
    dw_user: usize,
    dw_flags: u32,
    dw_loops: u32,
    lp_next: *mut c_void,
    reserved: usize,
}

#[repr(C)]
struct WaveInCapsW {
    w_mid: u16,
    w_pid: u16,
    v_driver_version: u32,
    sz_pname: [u16; 32],
    dw_formats: u32,
    w_channels: u16,
    w_reserved1: u16,
}

#[repr(C)]
struct WaveOutCapsW {
    w_mid: u16,
    w_pid: u16,
    v_driver_version: u32,
    sz_pname: [u16; 32],
    dw_formats: u32,
    w_channels: u16,
    w_reserved1: u16,
    dw_support: u32,
}

#[link(name = "winmm")]
extern "system" {
    fn waveInGetNumDevs() -> u32;
    fn waveInGetDevCapsW(u_device_id: usize, pwic: *mut WaveInCapsW, cbwic: u32) -> u32;
    fn waveInOpen(
        phwi: *mut *mut c_void,
        u_device_id: u32,
        pwfx: *const WaveFormatEx,
        dw_callback: usize,
        dw_instance: usize,
        fdw_open: u32,
    ) -> u32;
    fn waveInPrepareHeader(hwi: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
    fn waveInAddBuffer(hwi: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
    fn waveInStart(hwi: *mut c_void) -> u32;
    fn waveInReset(hwi: *mut c_void) -> u32;
    fn waveInUnprepareHeader(hwi: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
    fn waveInClose(hwi: *mut c_void) -> u32;

    fn waveOutGetNumDevs() -> u32;
    fn waveOutGetDevCapsW(u_device_id: usize, pwoc: *mut WaveOutCapsW, cbwoc: u32) -> u32;
    fn waveOutOpen(
        phwo: *mut *mut c_void,
        u_device_id: u32,
        pwfx: *const WaveFormatEx,
        dw_callback: usize,
        dw_instance: usize,
        fdw_open: u32,
    ) -> u32;
    fn waveOutPrepareHeader(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
    fn waveOutWrite(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
    fn waveOutReset(hwo: *mut c_void) -> u32;
    fn waveOutUnprepareHeader(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
    fn waveOutClose(hwo: *mut c_void) -> u32;
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateEventW(
        lp_event_attributes: *const c_void,
        b_manual_reset: i32,
        b_initial_state: i32,
        lp_name: *const u16,
    ) -> *mut c_void;
    fn WaitForSingleObject(h_handle: *mut c_void, dw_milliseconds: u32) -> u32;
    fn CloseHandle(h_object: *mut c_void) -> i32;
}

fn pcm_format() -> WaveFormatEx {
    let channels = u16::try_from(CHANNELS).unwrap_or(1);
    let block_align = channels * 2;
    WaveFormatEx {
        w_format_tag: WAVE_FORMAT_PCM,
        n_channels: channels,
        n_samples_per_sec: SAMPLE_RATE_HZ,
        n_avg_bytes_per_sec: SAMPLE_RATE_HZ * u32::from(block_align),
        n_block_align: block_align,
        w_bits_per_sample: 16,
        cb_size: 0,
    }
}

fn parse_device_id(id: Option<&str>) -> u32 {
    id.and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(WAVE_MAPPER)
}

fn decode_utf16_z(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

pub struct WinmmCapture {
    handle: *mut c_void,
    event: *mut c_void,
    headers: Box<[WaveHdr; NUM_BUFS]>,
    _buffers: Vec<Vec<u8>>,
    next_idx: usize,
}

// SAFETY: `WinmmCapture` owns its `HWAVEIN` handle, event, and pinned buffers exclusively
// and is moved to a single dedicated audio capture thread.
unsafe impl Send for WinmmCapture {}

impl WinmmCapture {
    pub fn open(capture_dev: Option<&str>) -> Result<Self> {
        // SAFETY: Creates an auto-reset Win32 event for `CALLBACK_EVENT`.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        if event.is_null() {
            anyhow::bail!("CreateEventW failed for WinmmCapture");
        }

        let fmt = pcm_format();
        let dev_id = parse_device_id(capture_dev);
        let mut handle: *mut c_void = std::ptr::null_mut();
        // SAFETY: `fmt` and `handle` are valid stack pointers; `event` is a valid Win32 event.
        let rc = unsafe {
            waveInOpen(
                &raw mut handle,
                dev_id,
                &raw const fmt,
                event as usize,
                0,
                CALLBACK_EVENT,
            )
        };
        if rc != MMSYSERR_NOERROR || handle.is_null() {
            // SAFETY: `event` is valid and owned here on failure.
            unsafe { CloseHandle(event) };
            anyhow::bail!("waveInOpen failed with code {rc}");
        }

        let mut buffers: Vec<Vec<u8>> = (0..NUM_BUFS).map(|_| vec![0u8; FRAME_BYTES]).collect();
        let mut headers = Box::new(std::array::from_fn(|i| WaveHdr {
            lp_data: buffers[i].as_mut_ptr(),
            dw_buffer_length: u32::try_from(FRAME_BYTES).unwrap_or(640),
            dw_bytes_recorded: 0,
            dw_user: 0,
            dw_flags: 0,
            dw_loops: 0,
            lp_next: std::ptr::null_mut(),
            reserved: 0,
        }));

        let hdr_size = u32::try_from(std::mem::size_of::<WaveHdr>()).unwrap_or(48);
        for hdr in headers.iter_mut() {
            // SAFETY: `handle` is open and `hdr` points to pinned buffer memory.
            let prep = unsafe { waveInPrepareHeader(handle, &raw mut *hdr, hdr_size) };
            if prep != MMSYSERR_NOERROR {
                // SAFETY: Clean up open handle and event on error.
                unsafe {
                    waveInClose(handle);
                    CloseHandle(event);
                }
                anyhow::bail!("waveInPrepareHeader failed with code {prep}");
            }
            // SAFETY: `hdr` is prepared and owned by `headers`.
            let add = unsafe { waveInAddBuffer(handle, &raw mut *hdr, hdr_size) };
            if add != MMSYSERR_NOERROR {
                // SAFETY: Clean up open handle and event on error.
                unsafe {
                    waveInReset(handle);
                    waveInClose(handle);
                    CloseHandle(event);
                }
                anyhow::bail!("waveInAddBuffer failed with code {add}");
            }
        }

        // SAFETY: `handle` has all buffers queued and is ready to start recording.
        let start_rc = unsafe { waveInStart(handle) };
        if start_rc != MMSYSERR_NOERROR {
            // SAFETY: Clean up open handle and event on error.
            unsafe {
                waveInReset(handle);
                waveInClose(handle);
                CloseHandle(event);
            }
            anyhow::bail!("waveInStart failed with code {start_rc}");
        }

        Ok(Self {
            handle,
            event,
            headers,
            _buffers: buffers,
            next_idx: 0,
        })
    }

    pub fn read_frame(&mut self, pcm: &mut [i16]) -> Result<()> {
        #[cfg(feature = "tracy")]
        let _tracy_span = tracing::info_span!("audio.read_frame").entered();
        if pcm.len() != FRAME_SAMPLES {
            anyhow::bail!(
                "expected {FRAME_SAMPLES} PCM samples for capture, got {}",
                pcm.len()
            );
        }

        let hdr_size = u32::try_from(std::mem::size_of::<WaveHdr>()).unwrap_or(48);
        let hdr = &mut self.headers[self.next_idx];
        let mut waits = 0u8;
        while (hdr.dw_flags & WHDR_DONE) == 0 {
            // SAFETY: `self.event` is a valid Win32 event handle.
            let w = unsafe { WaitForSingleObject(self.event, 200) };
            if w != WAIT_OBJECT_0 && w != WAIT_TIMEOUT {
                anyhow::bail!("WaitForSingleObject failed on capture: {w}");
            }
            waits += 1;
            if waits >= 5 && (hdr.dw_flags & WHDR_DONE) == 0 {
                anyhow::bail!("WinMM capture timed out waiting for audio buffer");
            }
        }

        let recorded = (hdr.dw_bytes_recorded as usize).min(FRAME_BYTES);
        let dst_bytes =
            // SAFETY: `pcm` has length `FRAME_SAMPLES` and `i16` has alignment 2.
            unsafe { std::slice::from_raw_parts_mut(pcm.as_mut_ptr().cast::<u8>(), FRAME_BYTES) };
        dst_bytes.fill(0);
        if recorded > 0 {
            // SAFETY: `hdr.lp_data` points to `FRAME_BYTES` valid bytes in `self._buffers`.
            let src = unsafe { std::slice::from_raw_parts(hdr.lp_data, recorded) };
            dst_bytes[..recorded].copy_from_slice(src);
        }

        hdr.dw_bytes_recorded = 0;
        hdr.dw_flags &= WHDR_PREPARED;
        // SAFETY: `hdr` remains prepared and pinned; re-queue it for capture.
        let rc = unsafe { waveInAddBuffer(self.handle, &raw mut *hdr, hdr_size) };
        if rc != MMSYSERR_NOERROR {
            anyhow::bail!("waveInAddBuffer failed with code {rc}");
        }
        self.next_idx = (self.next_idx + 1) % NUM_BUFS;
        Ok(())
    }

    pub fn latency_us(&self) -> Option<u64> {
        Some(20_000)
    }
}

impl Drop for WinmmCapture {
    fn drop(&mut self) {
        let hdr_size = u32::try_from(std::mem::size_of::<WaveHdr>()).unwrap_or(48);
        // SAFETY: Stops capture and returns all buffers before unpreparing and closing.
        unsafe {
            waveInReset(self.handle);
            for hdr in self.headers.iter_mut() {
                if (hdr.dw_flags & WHDR_PREPARED) != 0 {
                    waveInUnprepareHeader(self.handle, &raw mut *hdr, hdr_size);
                }
            }
            waveInClose(self.handle);
            CloseHandle(self.event);
        }
    }
}

pub struct WinmmPlayback {
    handle: *mut c_void,
    event: *mut c_void,
    headers: Box<[WaveHdr; NUM_BUFS]>,
    buffers: Vec<Vec<u8>>,
    in_use: [bool; NUM_BUFS],
    next_idx: usize,
}

// SAFETY: `WinmmPlayback` owns its `HWAVEOUT` handle, event, and pinned buffers exclusively
// and is moved to a single dedicated audio playback thread.
unsafe impl Send for WinmmPlayback {}

impl WinmmPlayback {
    pub fn open(playback_dev: Option<&str>) -> Result<Self> {
        // SAFETY: Creates an auto-reset Win32 event for `CALLBACK_EVENT`.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        if event.is_null() {
            anyhow::bail!("CreateEventW failed for WinmmPlayback");
        }

        let fmt = pcm_format();
        let dev_id = parse_device_id(playback_dev);
        let mut handle: *mut c_void = std::ptr::null_mut();
        // SAFETY: `fmt` and `handle` are valid stack pointers; `event` is a valid Win32 event.
        let rc = unsafe {
            waveOutOpen(
                &raw mut handle,
                dev_id,
                &raw const fmt,
                event as usize,
                0,
                CALLBACK_EVENT,
            )
        };
        if rc != MMSYSERR_NOERROR || handle.is_null() {
            // SAFETY: `event` is valid and owned here on failure.
            unsafe { CloseHandle(event) };
            anyhow::bail!("waveOutOpen failed with code {rc}");
        }

        let mut buffers: Vec<Vec<u8>> = (0..NUM_BUFS).map(|_| vec![0u8; FRAME_BYTES]).collect();
        let mut headers = Box::new(std::array::from_fn(|i| WaveHdr {
            lp_data: buffers[i].as_mut_ptr(),
            dw_buffer_length: u32::try_from(FRAME_BYTES).unwrap_or(640),
            dw_bytes_recorded: 0,
            dw_user: 0,
            dw_flags: 0,
            dw_loops: 0,
            lp_next: std::ptr::null_mut(),
            reserved: 0,
        }));

        let hdr_size = u32::try_from(std::mem::size_of::<WaveHdr>()).unwrap_or(48);
        for hdr in headers.iter_mut() {
            // SAFETY: `handle` is open and `hdr` points to pinned buffer memory.
            let prep = unsafe { waveOutPrepareHeader(handle, &raw mut *hdr, hdr_size) };
            if prep != MMSYSERR_NOERROR {
                // SAFETY: Clean up open handle and event on error.
                unsafe {
                    waveOutClose(handle);
                    CloseHandle(event);
                }
                anyhow::bail!("waveOutPrepareHeader failed with code {prep}");
            }
        }

        Ok(Self {
            handle,
            event,
            headers,
            buffers,
            in_use: [false; NUM_BUFS],
            next_idx: 0,
        })
    }

    pub fn write_frame(&mut self, pcm: &[i16]) -> Result<()> {
        #[cfg(feature = "tracy")]
        let _tracy_span = tracing::info_span!("audio.write_frame").entered();
        if pcm.len() != FRAME_SAMPLES {
            anyhow::bail!(
                "expected {FRAME_SAMPLES} PCM samples for playback, got {}",
                pcm.len()
            );
        }

        let idx = self.next_idx;
        let hdr = &mut self.headers[idx];
        if self.in_use[idx] {
            let mut waits = 0u8;
            while (hdr.dw_flags & WHDR_DONE) == 0 {
                // SAFETY: `self.event` is a valid Win32 event handle.
                let w = unsafe { WaitForSingleObject(self.event, 200) };
                if w != WAIT_OBJECT_0 && w != WAIT_TIMEOUT {
                    anyhow::bail!("WaitForSingleObject failed on playback: {w}");
                }
                waits += 1;
                if waits >= 5 && (hdr.dw_flags & WHDR_DONE) == 0 {
                    anyhow::bail!("WinMM playback timed out waiting for audio buffer");
                }
            }
        }

        // SAFETY: `pcm` has length `FRAME_SAMPLES` (`FRAME_BYTES` bytes).
        let src_bytes =
            unsafe { std::slice::from_raw_parts(pcm.as_ptr().cast::<u8>(), FRAME_BYTES) };
        self.buffers[idx][..FRAME_BYTES].copy_from_slice(src_bytes);
        hdr.dw_flags &= WHDR_PREPARED;

        let hdr_size = u32::try_from(std::mem::size_of::<WaveHdr>()).unwrap_or(48);
        // SAFETY: `hdr` is prepared and its buffer holds `FRAME_BYTES` valid PCM bytes.
        let rc = unsafe { waveOutWrite(self.handle, &raw mut *hdr, hdr_size) };
        if rc != MMSYSERR_NOERROR {
            anyhow::bail!("waveOutWrite failed with code {rc}");
        }
        self.in_use[idx] = true;
        self.next_idx = (idx + 1) % NUM_BUFS;
        Ok(())
    }

    pub fn latency_us(&self) -> Option<u64> {
        Some(40_000)
    }
}

impl Drop for WinmmPlayback {
    fn drop(&mut self) {
        let hdr_size = u32::try_from(std::mem::size_of::<WaveHdr>()).unwrap_or(48);
        // SAFETY: Stops playback and returns all buffers before unpreparing and closing.
        unsafe {
            waveOutReset(self.handle);
            for hdr in self.headers.iter_mut() {
                if (hdr.dw_flags & WHDR_PREPARED) != 0 {
                    waveOutUnprepareHeader(self.handle, &raw mut *hdr, hdr_size);
                }
            }
            waveOutClose(self.handle);
            CloseHandle(self.event);
        }
    }
}

pub struct WinmmAudioBackend;

impl WinmmAudioBackend {
    pub fn list_devices() -> Result<AudioDeviceList> {
        let mut inputs = Vec::new();
        // SAFETY: `waveInGetNumDevs` is a side-effect-free WinMM query.
        let in_count = unsafe { waveInGetNumDevs() };
        let in_caps_size = u32::try_from(std::mem::size_of::<WaveInCapsW>()).unwrap_or(80);
        for i in 0..in_count {
            let mut caps: WaveInCapsW =
                // SAFETY: Zeroed POD struct for `waveInGetDevCapsW`.
                unsafe { std::mem::zeroed() };
            // SAFETY: `caps` has exact size `in_caps_size`.
            if unsafe { waveInGetDevCapsW(i as usize, &raw mut caps, in_caps_size) }
                == MMSYSERR_NOERROR
            {
                let name = decode_utf16_z(&caps.sz_pname);
                inputs.push(AudioDeviceInfo {
                    id: i.to_string(),
                    name: if name.is_empty() {
                        format!("Microphone {i}")
                    } else {
                        name
                    },
                    kind: AudioDeviceKind::Input,
                    is_default: i == 0,
                });
            }
        }

        let mut outputs = Vec::new();
        // SAFETY: `waveOutGetNumDevs` is a side-effect-free WinMM query.
        let out_count = unsafe { waveOutGetNumDevs() };
        let out_caps_size = u32::try_from(std::mem::size_of::<WaveOutCapsW>()).unwrap_or(84);
        for i in 0..out_count {
            let mut caps: WaveOutCapsW =
                // SAFETY: Zeroed POD struct for `waveOutGetDevCapsW`.
                unsafe { std::mem::zeroed() };
            // SAFETY: `caps` has exact size `out_caps_size`.
            if unsafe { waveOutGetDevCapsW(i as usize, &raw mut caps, out_caps_size) }
                == MMSYSERR_NOERROR
            {
                let name = decode_utf16_z(&caps.sz_pname);
                outputs.push(AudioDeviceInfo {
                    id: i.to_string(),
                    name: if name.is_empty() {
                        format!("Speaker {i}")
                    } else {
                        name
                    },
                    kind: AudioDeviceKind::Output,
                    is_default: i == 0,
                });
            }
        }

        disambiguate_device_names(&mut inputs);
        disambiguate_device_names(&mut outputs);
        Ok(AudioDeviceList { inputs, outputs })
    }
}
