/// Synthesizes a short, soft two-note PCM16 mono 44.1 kHz WAV chime for desktop
/// notification playback on Linux compositors whose notification daemon ignores
/// the `org.freedesktop.Notifications` `sound-name` D-Bus hint.
#[cfg_attr(
    not(target_os = "linux"),
    allow(
        dead_code,
        reason = "used on Linux notification chime playback and in unit tests"
    )
)]
#[must_use]
pub fn synthesize_notification_chime_wav() -> Vec<u8> {
    const SAMPLE_RATE: u32 = 44_100;
    const DURATION_SECS: f32 = 0.28;
    const NUM_SAMPLES: usize = (SAMPLE_RATE as f32 * DURATION_SECS) as usize;
    const DATA_BYTES: u32 = (NUM_SAMPLES * 2) as u32;
    const RIFF_SIZE: u32 = 36 + DATA_BYTES;

    let mut wav = Vec::with_capacity(44 + DATA_BYTES as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&RIFF_SIZE.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&DATA_BYTES.to_le_bytes());

    let notes: [(f32, f32, f32); 2] = [(1046.50, 0.00, 0.14), (1318.51, 0.09, 0.19)];
    let two_pi = std::f32::consts::TAU;
    for i in 0..NUM_SAMPLES {
        let t = i as f32 / SAMPLE_RATE as f32;
        let mut sample = 0.0f32;
        for &(freq, start, dur) in &notes {
            if t >= start && t < start + dur {
                let local = t - start;
                let attack = (local / 0.008).min(1.0);
                let decay = (-local * 14.0).exp();
                sample += (two_pi * freq * local).sin() * attack * decay * 0.22;
            }
        }
        let clamped = sample.clamp(-0.95, 0.95);
        let pcm = (clamped * f32::from(i16::MAX)) as i16;
        wav.extend_from_slice(&pcm.to_le_bytes());
    }
    wav
}

/// Ensures the synthesized notification chime WAV exists in `dir` and returns its path.
#[cfg(target_os = "linux")]
pub async fn ensure_notification_chime_wav_file(
    dir: &std::path::Path,
) -> std::io::Result<std::path::PathBuf> {
    tokio::fs::create_dir_all(dir).await?;
    let path = dir.join("alolite-notification-chime.wav");
    tokio::fs::write(&path, synthesize_notification_chime_wav()).await?;
    Ok(path)
}

pub(super) const NOTIFICATION_APP_ICON_BYTES: &[u8] =
    include_bytes!("../../../../../assets/app_icon.png");
const NOTIFICATION_AVATAR_MAX_DOWNLOAD_BYTES: usize = 2 * 1024 * 1024;
const NOTIFICATION_AVATAR_MAX_REDIRECTS: usize = 5;
const NOTIFICATION_AVATARS_MAX_BYTES: u64 = 32 * 1024 * 1024;
const NOTIFICATION_AVATARS_MAX_FILES: usize = 512;
const NOTIFICATION_AVATARS_PRUNE_INTERVAL: u64 = 32;
const NOTIFICATION_STALE_TMP_AGE: std::time::Duration = std::time::Duration::from_secs(300);

static NOTIFICATION_AVATAR_WRITE_COUNT: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// Escapes Pango/HTML markup metacharacters (`&`, `<`, `>`) for Freedesktop D-Bus notification
/// bodies so untrusted message text cannot inject tags or trigger daemon XML parse failures.
#[cfg(any(target_os = "linux", test))]
#[must_use]
pub fn escape_freedesktop_notification_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

fn notification_http_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        let policy = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= NOTIFICATION_AVATAR_MAX_REDIRECTS {
                return attempt.stop();
            }
            if alolite_core::services::media_pipeline::validate_media_url(attempt.url().as_str())
                .is_err()
            {
                return attempt.error("blocked redirect target");
            }
            attempt.follow()
        });
        reqwest::Client::builder()
            .redirect(policy)
            .timeout(std::time::Duration::from_millis(1500))
            .build()
            .unwrap_or_else(|_err| reqwest::Client::new())
    })
}

#[cfg(any(target_os = "linux", test))]
pub const LINUX_REVERSE_DNS_APP_ID: &str = "io.github.ngxccc.alolite";

async fn write_app_icon_if_stale(path: &std::path::Path) -> std::io::Result<()> {
    let up_to_date = tokio::fs::metadata(path)
        .await
        .is_ok_and(|meta| meta.is_file() && meta.len() == NOTIFICATION_APP_ICON_BYTES.len() as u64);
    if !up_to_date {
        let write_path = path.to_path_buf();
        tokio::task::spawn_blocking(move || {
            alolite_core::common::data_dir::ensure_parent_dir(&write_path)
                .map_err(|err| std::io::Error::other(err.to_string()))?;
            alolite_core::common::data_dir::write_private_atomic(
                &write_path,
                NOTIFICATION_APP_ICON_BYTES,
            )
            .map_err(|err| std::io::Error::other(err.to_string()))
        })
        .await
        .map_err(|err| std::io::Error::other(err.to_string()))??;
    }
    Ok(())
}

/// Ensures the AloLite notification app icon PNG exists in `dir` with private permissions and
/// atomic writes, and returns its path.
pub async fn ensure_notification_app_icon_file(
    dir: &std::path::Path,
) -> std::io::Result<std::path::PathBuf> {
    let path = dir.join("alolite-notification-icon.png");
    write_app_icon_if_stale(&path).await?;
    Ok(path)
}

/// Resolves the Linux XDG data home directory, ignoring empty or relative `XDG_DATA_HOME` values
/// per the XDG Base Directory Specification.
#[cfg(any(target_os = "linux", test))]
#[must_use]
pub fn resolve_linux_xdg_data_home(
    xdg_data_home: Option<&str>,
    home: Option<&std::ffi::OsStr>,
) -> Option<std::path::PathBuf> {
    if let Some(trimmed) = xdg_data_home.map(str::trim).filter(|s| !s.is_empty()) {
        if trimmed.starts_with('/') {
            return Some(std::path::PathBuf::from(trimmed));
        }
    }
    home.filter(|h| !h.is_empty())
        .map(|h| std::path::PathBuf::from(h).join(".local/share"))
}

/// Returns the deduplicated Linux hicolor icon names to install for `desktop_entry`.
#[cfg(any(target_os = "linux", test))]
#[must_use]
pub fn linux_hicolor_icon_names(desktop_entry: &str) -> Vec<&str> {
    let mut names = vec![desktop_entry];
    if desktop_entry != LINUX_REVERSE_DNS_APP_ID {
        names.push(LINUX_REVERSE_DNS_APP_ID);
    }
    names
}

/// Ensures `xdg_data_home/icons/hicolor/256x256/apps/<icon_name>.png` exists with atomic writes
/// for Linux D-Bus notification daemons, such as Quickshell/Qt, that resolve `app_icon` via the
/// XDG icon theme.
#[cfg(any(target_os = "linux", test))]
pub async fn ensure_linux_hicolor_app_icon(
    xdg_data_home: &std::path::Path,
    icon_name: &str,
) -> std::io::Result<std::path::PathBuf> {
    let trimmed = icon_name.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invalid linux hicolor icon name",
        ));
    }
    let path = xdg_data_home
        .join("icons")
        .join("hicolor")
        .join("256x256")
        .join("apps")
        .join(format!("{trimmed}.png"));
    write_app_icon_if_stale(&path).await?;
    Ok(path)
}

/// Decodes a local notification icon or avatar file into a D-Bus `notify_rust::Image` with bounded
/// decode dimensions and allocation limits. Intended to run on a blocking worker thread.
#[cfg(target_os = "linux")]
pub fn load_dbus_image_data_blocking(path: &std::path::Path) -> Result<notify_rust::Image, String> {
    let mut reader = image::ImageReader::open(path)
        .map_err(|err| format!("open image failed: {err}"))?
        .with_guessed_format()
        .map_err(|err| format!("guess image format failed: {err}"))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(16 * 1024 * 1024);
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|err| format!("decode image failed: {err}"))?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let width = i32::try_from(w).map_err(|err| format!("image width overflow: {err}"))?;
    let height = i32::try_from(h).map_err(|err| format!("image height overflow: {err}"))?;
    notify_rust::Image::from_rgba(width, height, img.into_raw())
        .map_err(|err| format!("build D-Bus image data failed: {err}"))
}

#[must_use]
pub fn cached_notification_avatar_path(
    dir: &std::path::Path,
    avatar_url: &str,
) -> std::path::PathBuf {
    use sha2::{Digest, Sha256};
    let hash = alolite_core::common::hex_lower(&Sha256::digest(avatar_url.as_bytes()));
    let short = hash.get(..16).unwrap_or("0000000000000000");
    dir.join("notification-avatars")
        .join(format!("ava_{short}.png"))
}

fn safe_rendered_avatar_cache_path(
    rendered_media_dir: &std::path::Path,
    thread_id: &str,
) -> std::path::PathBuf {
    let stem = alolite_core::common::data_dir::safe_media_cache_stem(&format!("ava_{thread_id}"));
    rendered_media_dir.join(format!("{stem}.png"))
}

pub(super) async fn prune_notification_avatars_with_limits(
    cache_dir: &std::path::Path,
    max_bytes: u64,
    max_files: usize,
    stale_tmp_age: std::time::Duration,
) {
    let Ok(mut entries) = tokio::fs::read_dir(cache_dir).await else {
        return;
    };
    let now = std::time::SystemTime::now();
    let mut png_files: Vec<(std::path::PathBuf, u64, std::time::SystemTime)> = Vec::new();
    let mut total_bytes: u64 = 0;

    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        let Ok(meta) = entry.metadata().await else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        if name_str.starts_with(".session-tmp") || name_str.ends_with(".tmp") {
            if now
                .duration_since(modified)
                .is_ok_and(|age| age >= stale_tmp_age)
            {
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort stale notification avatar temp cleanup"
                )]
                let _ = tokio::fs::remove_file(&path).await;
            }
            continue;
        }
        if name_str.ends_with(".png") {
            let size = meta.len();
            total_bytes = total_bytes.saturating_add(size);
            png_files.push((path, size, modified));
        }
    }

    if total_bytes <= max_bytes && png_files.len() <= max_files {
        return;
    }

    png_files.sort_by_key(|(_, _, modified)| *modified);
    let mut remaining_files = png_files.len();
    for (path, size, _) in png_files {
        if total_bytes <= max_bytes && remaining_files <= max_files {
            break;
        }
        if tokio::fs::remove_file(&path).await.is_ok() {
            total_bytes = total_bytes.saturating_sub(size);
            remaining_files = remaining_files.saturating_sub(1);
        }
    }
}

async fn maybe_prune_notification_avatars(cache_dir: &std::path::Path) {
    let count = NOTIFICATION_AVATAR_WRITE_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if count.is_multiple_of(NOTIFICATION_AVATARS_PRUNE_INTERVAL) {
        prune_notification_avatars_with_limits(
            cache_dir,
            NOTIFICATION_AVATARS_MAX_BYTES,
            NOTIFICATION_AVATARS_MAX_FILES,
            NOTIFICATION_STALE_TMP_AGE,
        )
        .await;
    }
}

pub(super) fn encode_notification_avatar_png(bytes: &[u8], dest: &std::path::Path) -> bool {
    let dyn_img = match alolite_core::services::thumbnail::decode_bounded_image(bytes) {
        Ok(img) => img,
        Err(err) => {
            alolite_core::logger::log_tag(
                "notifications",
                alolite_core::logger::LogLevel::Debug,
                &format!("rejected notification avatar image: {err:?}"),
            );
            return false;
        }
    };
    let rgba = dyn_img.to_rgba8();
    let side = rgba.width().min(rgba.height()).max(1);
    let x0 = (rgba.width() - side) / 2;
    let y0 = (rgba.height() - side) / 2;
    let cropped = image::imageops::crop_imm(&rgba, x0, y0, side, side).to_image();
    let resized = if side != 128 {
        image::imageops::resize(&cropped, 128, 128, image::imageops::FilterType::Triangle)
    } else {
        cropped
    };

    let mut png_bytes = Vec::new();
    if let Err(err) = image::DynamicImage::ImageRgba8(resized).write_to(
        &mut std::io::Cursor::new(&mut png_bytes),
        image::ImageFormat::Png,
    ) {
        alolite_core::logger::log_tag(
            "notifications",
            alolite_core::logger::LogLevel::Warn,
            &format!("failed to encode notification avatar png: {err}"),
        );
        return false;
    }

    if let Err(err) = alolite_core::common::data_dir::ensure_parent_dir(dest) {
        alolite_core::logger::log_tag(
            "notifications",
            alolite_core::logger::LogLevel::Warn,
            &format!("failed to prepare notification avatar dir: {err}"),
        );
        return false;
    }
    if let Err(err) = alolite_core::common::data_dir::write_private_atomic(dest, &png_bytes) {
        alolite_core::logger::log_tag(
            "notifications",
            alolite_core::logger::LogLevel::Warn,
            &format!(
                "failed to write notification avatar {}: {err}",
                dest.display()
            ),
        );
        return false;
    }
    true
}

async fn is_existing_file(path: &std::path::Path) -> bool {
    let owned = path.to_path_buf();
    tokio::task::spawn_blocking(move || owned.is_file())
        .await
        .unwrap_or(false)
}

/// Resolves a local sender/thread avatar PNG path when `show_avatar` is enabled.
/// Returns `None` if disabled or no cached/fetched avatar is available.
pub async fn prepare_notification_avatar_file(
    icon_cache_dir: &std::path::Path,
    rendered_media_cache_dir: Option<&std::path::Path>,
    thread_id: &str,
    avatar_url: Option<&str>,
    show_avatar: bool,
) -> Option<std::path::PathBuf> {
    if !show_avatar {
        return None;
    }

    let trimmed_url = avatar_url
        .map(str::trim)
        .filter(|u| !u.is_empty() && !u.ends_with("/default"));

    // 1. Prefer URL-keyed notification avatar cache when an HTTP(S) avatar URL is provided so
    //    updated contact avatars are reflected immediately without serving stale thread PNGs.
    if let Some(raw_url) = trimmed_url {
        if raw_url.starts_with("http://") || raw_url.starts_with("https://") {
            let cached = cached_notification_avatar_path(icon_cache_dir, raw_url);
            if is_existing_file(&cached).await {
                return Some(cached);
            }
        }
    }

    // 2. Reuse the UI's sanitized rendered avatar cache (`stickers_cache/v2/ava_<safe>.png`).
    if let Some(rendered_dir) = rendered_media_cache_dir {
        let rendered_ava = safe_rendered_avatar_cache_path(rendered_dir, thread_id);
        if is_existing_file(&rendered_ava).await {
            return Some(rendered_ava);
        }
    }

    // 3. Fetch remote HTTP(S) avatars through SSRF validation, bounded streaming, and pixel-bomb
    //    limits. Local filesystem paths in `avatar_url` are intentionally rejected.
    if let Some(raw_url) = trimmed_url {
        if raw_url.starts_with("http://") || raw_url.starts_with("https://") {
            let fetch_url = alolite_core::protocol::messaging::attachments::jxl_to_jpg_url(raw_url);
            if let Err(err) = alolite_core::services::media_pipeline::validate_media_url(&fetch_url)
            {
                alolite_core::logger::log_tag(
                    "notifications",
                    alolite_core::logger::LogLevel::Warn,
                    &format!("blocked unsafe notification avatar url: {err:?}"),
                );
                return None;
            }
            let cached = cached_notification_avatar_path(icon_cache_dir, raw_url);
            let resp = match notification_http_client().get(&fetch_url).send().await {
                Ok(resp) => resp,
                Err(err) => {
                    alolite_core::logger::log_tag(
                        "notifications",
                        alolite_core::logger::LogLevel::Debug,
                        &format!("notification avatar fetch failed: {err}"),
                    );
                    return None;
                }
            };
            let raw_vec = match alolite_core::services::media_resources::read_bounded_response(
                resp,
                NOTIFICATION_AVATAR_MAX_DOWNLOAD_BYTES,
            )
            .await
            {
                Ok(bytes) => bytes,
                Err(err) => {
                    alolite_core::logger::log_tag(
                        "notifications",
                        alolite_core::logger::LogLevel::Debug,
                        &format!("notification avatar download rejected: {err:?}"),
                    );
                    return None;
                }
            };
            let dest = cached.clone();
            match tokio::task::spawn_blocking(move || {
                encode_notification_avatar_png(&raw_vec, &dest)
            })
            .await
            {
                Ok(true) => {
                    if let Some(parent) = cached.parent() {
                        maybe_prune_notification_avatars(parent).await;
                    }
                    return Some(cached);
                }
                Ok(false) => {}
                Err(err) => {
                    alolite_core::logger::log_tag(
                        "notifications",
                        alolite_core::logger::LogLevel::Warn,
                        &format!("notification avatar encode task failed: {err}"),
                    );
                }
            }
        }
    }
    None
}

/// Resolves the best local icon PNG path for an OS notification:
/// 1. Cached or fetched sender/thread avatar when `show_avatar` is enabled.
/// 2. Embedded AloLite app icon (`alolite-notification-icon.png`) as fallback.
#[cfg(any(not(target_os = "linux"), test))]
pub async fn prepare_notification_icon_file(
    icon_cache_dir: &std::path::Path,
    rendered_media_cache_dir: Option<&std::path::Path>,
    thread_id: &str,
    avatar_url: Option<&str>,
    show_avatar: bool,
) -> Option<std::path::PathBuf> {
    if let Some(avatar) = prepare_notification_avatar_file(
        icon_cache_dir,
        rendered_media_cache_dir,
        thread_id,
        avatar_url,
        show_avatar,
    )
    .await
    {
        return Some(avatar);
    }

    match ensure_notification_app_icon_file(icon_cache_dir).await {
        Ok(path) => Some(path),
        Err(err) => {
            alolite_core::logger::log_tag(
                "notifications",
                alolite_core::logger::LogLevel::Debug,
                &format!("prepare notification app icon failed: {err}"),
            );
            None
        }
    }
}
