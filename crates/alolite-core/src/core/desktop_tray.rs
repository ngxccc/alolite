//! Platform-independent desktop tray helpers: CLI flags, unread badge aggregation,
//! and pure-Rust RGBA badge icon compositing.
//! Kept in `alolite-core` so all badge counting and icon rendering logic is
//! exercised by `cargo test -p alolite-core` across headless Linux and Windows CI.

use std::collections::{HashMap, HashSet};

use image::imageops::FilterType;
use image::ImageFormat;

use crate::clock;
use crate::core::events::CoreEvent;
use crate::core::settings::AppSettings;
use crate::protocol::messaging::unread::state::compare_ids;
use crate::protocol::messaging::unread::UnreadState;
use crate::protocol::messaging::Thread;

/// Returns `true` when CLI arguments request starting the desktop window hidden in the tray.
/// Accepts both `--start-hidden` and `--hidden` (standard autostart convention).
pub fn parse_start_hidden_flag(args: &[String]) -> bool {
    args.iter()
        .any(|arg| arg == "--start-hidden" || arg == "--hidden")
}

/// Extracts `--profile <name>` or `--profile=<name>` from CLI arguments for tray labelling.
pub fn parse_profile_arg(args: &[String]) -> Option<String> {
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--profile" {
            if let Some(val) = args.get(i + 1) {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
            i += 2;
            continue;
        }
        if let Some(val) = args[i].strip_prefix("--profile=") {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
        i += 1;
    }
    None
}

/// Formats the short numeric badge string (`1`..`99`, or `99+` for 100+).
pub fn format_badge_label(count: u32) -> Option<String> {
    if count == 0 {
        None
    } else if count > 99 {
        Some("99+".to_string())
    } else {
        Some(count.to_string())
    }
}

/// Formats the base tray title (`AloLite` or `AloLite (<profile>)`).
pub fn format_tray_title(profile: Option<&str>) -> String {
    match profile.map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => format!("AloLite ({p})"),
        None => "AloLite".to_string(),
    }
}

/// Formats the unread summary line in Vietnamese, or `None` when `unread_count == 0`.
pub fn format_tray_unread_summary(unread_count: u32) -> Option<String> {
    format_badge_label(unread_count).map(|label| format!("{label} tin nhắn chưa đọc"))
}

/// Formats the tray tooltip text in Vietnamese, including optional profile name and unread count.
pub fn format_tray_tooltip(profile: Option<&str>, unread_count: u32) -> String {
    let base = format_tray_title(profile);
    match format_tray_unread_summary(unread_count) {
        Some(summary) => format!("{base} — {summary}"),
        None => base,
    }
}

#[derive(Debug, Clone, Default)]
struct ThreadBadgeEntry {
    unread: UnreadState,
    presentation_muted: bool,
    presentation_hidden: bool,
}

impl ThreadBadgeEntry {
    fn from_thread(thread: &Thread) -> Self {
        Self {
            unread: thread.unread.clone(),
            presentation_muted: thread.presentation.muted,
            presentation_hidden: thread.presentation.hidden,
        }
    }

    fn merge_thread(&mut self, incoming: &Thread) {
        let mut merged_unread = self.unread.clone();
        if incoming.unread.fresh
            && (merged_unread.last_seen_id.is_some() || incoming.unread.last_seen_id.is_some())
        {
            merged_unread.merge_metadata(&incoming.unread);
        } else {
            if let Some(seen) = &incoming.unread.last_seen_id {
                merged_unread.advance_seen(seen);
            }
            for id in &incoming.unread.unread_ids {
                let after_seen = merged_unread.last_seen_id.as_deref().is_none_or(|seen| {
                    compare_ids(id, seen) != Some(std::cmp::Ordering::Less)
                        && compare_ids(id, seen) != Some(std::cmp::Ordering::Equal)
                });
                if after_seen {
                    merged_unread.unread_ids.insert(id.clone());
                }
            }
            for id in &incoming.unread.mention_ids {
                if merged_unread.unread_ids.contains(id) {
                    merged_unread.mention_ids.insert(id.clone());
                }
            }
            if incoming.unread.settings_fresh {
                merged_unread.muted = incoming.unread.muted;
                merged_unread.muted_until = incoming.unread.muted_until;
                merged_unread.marked_unread = incoming.unread.marked_unread;
                merged_unread.settings_fresh = true;
            } else if incoming.unread.marked_unread {
                merged_unread.marked_unread = true;
            }
        }
        self.unread = merged_unread;
        if incoming.unread.settings_fresh {
            self.presentation_muted = incoming.presentation.muted;
            self.presentation_hidden = incoming.presentation.hidden;
        } else {
            if incoming.presentation.muted {
                self.presentation_muted = true;
            }
            if incoming.presentation.hidden {
                self.presentation_hidden = true;
            }
        }
    }

    fn is_muted_at(&self, settings_muted_until: Option<i64>, now_unix: i64) -> bool {
        if let Some(until) = settings_muted_until {
            return until == -1 || until > now_unix;
        }
        if self.unread.muted {
            return self.unread.muted_until.is_none_or(|until| until > now_unix);
        }
        if self.unread.settings_fresh {
            return false;
        }
        self.presentation_muted
    }

    fn unread_contribution(&self) -> u32 {
        let count = self.unread.unread_ids.len();
        if count > 0 {
            u32::try_from(count).unwrap_or(u32::MAX)
        } else if self.unread.marked_unread {
            1
        } else {
            0
        }
    }
}

/// Tracks merged per-thread unread, mute, and hidden state across `CoreEvent` updates
/// so desktop tray and launcher badges stay accurate even when the window is hidden.
/// Excludes muted and hidden threads; counts `unread_ids.len()` or `1` for `marked_unread`.
#[derive(Debug, Clone, Default)]
pub struct UnreadBadgeTracker {
    threads: HashMap<String, ThreadBadgeEntry>,
    muted_threads: HashMap<String, i64>,
    hidden_threads: HashSet<String>,
}

impl UnreadBadgeTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Merges an initial bootstrap snapshot into tracked state without dropping earlier live events.
    pub fn seed_from_snapshot(&mut self, threads: &[Thread], settings: &AppSettings) -> u32 {
        for t in threads {
            self.threads
                .entry(t.id.clone())
                .and_modify(|e| e.merge_thread(t))
                .or_insert_with(|| ThreadBadgeEntry::from_thread(t));
        }
        self.apply_settings(settings)
    }

    /// Applies updated `AppSettings` (muted & hidden thread sets) and reconciles cached flags.
    pub fn apply_settings(&mut self, settings: &AppSettings) -> u32 {
        self.muted_threads.clone_from(&settings.muted_threads);
        let prev_hidden =
            std::mem::replace(&mut self.hidden_threads, settings.hidden_threads.clone());
        let now = clock::unix_now();
        for (id, entry) in &mut self.threads {
            if self.hidden_threads.contains(id) {
                entry.presentation_hidden = true;
            } else if prev_hidden.contains(id) {
                entry.presentation_hidden = false;
            }
            if let Some(&until) = self.muted_threads.get(id) {
                let active = until == -1 || until > now;
                entry.unread.muted = active;
                entry.unread.muted_until = if until > 0 { Some(until) } else { None };
                entry.presentation_muted = active;
            } else {
                entry.unread.muted = false;
                entry.unread.muted_until = None;
                entry.presentation_muted = false;
            }
        }
        self.total_unread_at(now)
    }

    /// Processes a `CoreEvent`, returning `Some(total_unread)` when badge state may have changed.
    pub fn apply_event(&mut self, event: &CoreEvent) -> Option<u32> {
        match event {
            CoreEvent::ThreadsUpdated(threads) | CoreEvent::PhoneSyncFinished { threads, .. } => {
                for t in threads {
                    self.threads
                        .entry(t.id.clone())
                        .and_modify(|e| e.merge_thread(t))
                        .or_insert_with(|| ThreadBadgeEntry::from_thread(t));
                }
                Some(self.total_unread())
            }
            CoreEvent::AccountSwitched { threads, .. } => {
                self.threads.clear();
                self.muted_threads.clear();
                self.hidden_threads.clear();
                for t in threads {
                    self.threads
                        .insert(t.id.clone(), ThreadBadgeEntry::from_thread(t));
                }
                Some(self.total_unread())
            }
            CoreEvent::ThreadDeleted { thread_id, aliases } => {
                self.threads.remove(thread_id);
                for alias in aliases {
                    self.threads.remove(alias);
                }
                Some(self.total_unread())
            }
            CoreEvent::SettingsUpdated(settings) => Some(self.apply_settings(settings)),
            CoreEvent::MuteSnapshotSynced(map) => {
                self.muted_threads.clone_from(map);
                let now = clock::unix_now();
                for (id, entry) in &mut self.threads {
                    if let Some(&until) = self.muted_threads.get(id) {
                        let active = until == -1 || until > now;
                        entry.unread.muted = active;
                        entry.unread.muted_until = if until > 0 { Some(until) } else { None };
                        entry.presentation_muted = active;
                    } else {
                        entry.unread.muted = false;
                        entry.unread.muted_until = None;
                        entry.presentation_muted = false;
                    }
                }
                Some(self.total_unread_at(now))
            }
            CoreEvent::MuteEventsReceived(events) => {
                let now = clock::unix_now();
                for ev in events {
                    let active = ev.muted && ev.muted_until.is_none_or(|until| until > now);
                    if active {
                        let until = ev.muted_until.unwrap_or(-1);
                        self.muted_threads.insert(ev.thread_id.clone(), until);
                    } else {
                        self.muted_threads.remove(&ev.thread_id);
                    }
                    if let Some(entry) = self.threads.get_mut(&ev.thread_id) {
                        entry.unread.muted = active;
                        entry.unread.muted_until = if active { ev.muted_until } else { None };
                        entry.unread.settings_fresh = true;
                        entry.presentation_muted = active;
                    }
                }
                Some(self.total_unread_at(now))
            }
            CoreEvent::LoggedOut | CoreEvent::LocalDataWiped | CoreEvent::SessionExpired(_) => {
                self.threads.clear();
                self.muted_threads.clear();
                self.hidden_threads.clear();
                Some(0)
            }
            _ => None,
        }
    }

    /// Marks a thread read locally and advances `last_seen_id` so stale polls cannot resurrect it.
    pub fn mark_thread_read(&mut self, thread_id: &str, seen_id: Option<&str>) -> u32 {
        if let Some(entry) = self.threads.get_mut(thread_id) {
            if let Some(id) = seen_id.map(str::trim).filter(|s| !s.is_empty()) {
                entry.unread.advance_seen(id);
            } else if let Some(max_id) = entry
                .unread
                .unread_ids
                .iter()
                .max_by(|a, b| compare_ids(a, b).unwrap_or_else(|| a.cmp(b)))
                .cloned()
            {
                entry.unread.advance_seen(&max_id);
            }
            entry.unread.unread_ids.clear();
            entry.unread.mention_ids.clear();
            entry.unread.marked_unread = false;
        }
        self.total_unread()
    }

    /// Applies an explicit `MarkThreadUnread` command.
    pub fn mark_thread_unread(&mut self, thread_id: &str, unread: bool) -> u32 {
        let entry = self.threads.entry(thread_id.to_string()).or_default();
        if unread {
            entry.unread.marked_unread = true;
        } else {
            if let Some(max_id) = entry
                .unread
                .unread_ids
                .iter()
                .max_by(|a, b| compare_ids(a, b).unwrap_or_else(|| a.cmp(b)))
                .cloned()
            {
                entry.unread.advance_seen(&max_id);
            }
            entry.unread.unread_ids.clear();
            entry.unread.mention_ids.clear();
            entry.unread.marked_unread = false;
        }
        self.total_unread()
    }

    /// Returns the earliest future temporary mute expiry timestamp (unix seconds) among threads
    /// that currently have unread items, so the desktop tray worker can recompute on expiry.
    pub fn next_mute_expiry(&self, now_unix: i64) -> Option<i64> {
        let mut earliest: Option<i64> = None;
        for (id, entry) in &self.threads {
            if entry.presentation_hidden
                || self.hidden_threads.contains(id)
                || entry.unread_contribution() == 0
            {
                continue;
            }
            let candidates = [
                self.muted_threads.get(id).copied(),
                entry.unread.muted_until,
            ];
            for until in candidates.into_iter().flatten() {
                if until > now_unix {
                    earliest = Some(earliest.map_or(until, |cur| cur.min(until)));
                }
            }
        }
        earliest
    }

    /// Computes total unread badge count at the current wall-clock unix timestamp.
    pub fn total_unread(&self) -> u32 {
        self.total_unread_at(clock::unix_now())
    }

    /// Deterministic unread badge count at a specific unix timestamp (seconds).
    pub fn total_unread_at(&self, now_unix: i64) -> u32 {
        let mut total: u32 = 0;
        for (id, entry) in &self.threads {
            if entry.presentation_hidden || self.hidden_threads.contains(id) {
                continue;
            }
            if entry.is_muted_at(self.muted_threads.get(id).copied(), now_unix) {
                continue;
            }
            total = total.saturating_add(entry.unread_contribution());
        }
        total
    }
}

/// Raw RGBA8 icon buffer ready to pass to `tauri::image::Image::new_owned`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaIcon {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Pure-Rust tray & taskbar badge compositor over a base RGBA app icon.
#[derive(Debug, Clone)]
pub struct BadgeIconCompositor {
    base: RgbaIcon,
}

impl BadgeIconCompositor {
    /// Decodes a PNG byte slice, trims transparent/shadow padding, and scales to `target_size x target_size` (minimum 16px).
    pub fn from_png_bytes(png_bytes: &[u8], target_size: u32) -> anyhow::Result<Self> {
        let size = target_size.max(16);
        let img = image::load_from_memory_with_format(png_bytes, ImageFormat::Png)?.to_rgba8();
        let trimmed = trim_icon_padding(&img);
        let resized = if trimmed.width() == size && trimmed.height() == size {
            trimmed
        } else {
            image::imageops::resize(&trimmed, size, size, FilterType::Lanczos3)
        };
        Ok(Self {
            base: RgbaIcon {
                width: resized.width(),
                height: resized.height(),
                rgba: resized.into_raw(),
            },
        })
    }

    /// Returns the unmodified base tray icon.
    pub fn base_icon(&self) -> RgbaIcon {
        self.base.clone()
    }

    /// Composites a red unread badge (`1`..`99`, `99+`) into the top-right corner of the base icon.
    /// Returns the clean base icon when `count == 0`.
    pub fn tray_icon_for_count(&self, count: u32) -> RgbaIcon {
        let Some(label) = format_badge_label(count) else {
            return self.base.clone();
        };
        let mut icon = self.base.clone();
        let w = icon.width as i32;
        let h = icon.height as i32;

        // Keep 3-char "99+" compact so the app icon stays recognizable at 64x64.
        let mut glyph_scale = if label.len() >= 3 {
            ((w.min(h) / 48).max(1)) as u32
        } else {
            ((w.min(h) / 32).max(1)) as u32
        };
        while glyph_scale > 1 && (measure_text_width(&label, glyph_scale) as i32) + 6 > w - 2 {
            glyph_scale -= 1;
        }

        let text_w = measure_text_width(&label, glyph_scale) as i32;
        let text_h = (7 * glyph_scale) as i32;
        let pad_x = (3 * glyph_scale as i32).max(3);
        let pad_y = (2 * glyph_scale as i32).max(2);

        let pill_h = (text_h + pad_y * 2).min(h - 2).max(text_h + 2);
        let pill_w = (text_w + pad_x * 2).max(pill_h).min(w - 2);
        let x0 = (w - pill_w - 1).max(0);
        let y0 = 1.min((h - pill_h).max(0));

        // Subtle outer border for contrast against both light and dark desktop panels.
        draw_rounded_pill(
            &mut icon,
            (x0 - 1).max(0),
            (y0 - 1).max(0),
            (pill_w + 2).min(w),
            (pill_h + 2).min(h),
            [255, 255, 255, 235],
        );
        draw_rounded_pill(&mut icon, x0, y0, pill_w, pill_h, [229, 57, 53, 255]);

        let tx = x0 + (pill_w - text_w) / 2;
        let ty = y0 + (pill_h - text_h) / 2;
        draw_bitmap_text(&mut icon, &label, tx, ty, glyph_scale, [255, 255, 255, 255]);
        icon
    }

    /// Renders a standalone 32x32 transparent RGBA badge icon for Windows taskbar `set_overlay_icon`.
    /// Returns `None` when `count == 0` so the caller clears the overlay icon.
    pub fn overlay_badge_for_count(count: u32) -> Option<RgbaIcon> {
        let label = format_badge_label(count)?;
        let size: i32 = 32;
        let mut icon = RgbaIcon {
            width: size as u32,
            height: size as u32,
            rgba: vec![0u8; (size * size * 4) as usize],
        };

        let glyph_scale: u32 = if label.len() >= 3 { 1 } else { 2 };
        let text_w = measure_text_width(&label, glyph_scale) as i32;
        let text_h = (7 * glyph_scale) as i32;

        draw_rounded_pill(&mut icon, 1, 1, size - 2, size - 2, [255, 255, 255, 240]);
        draw_rounded_pill(&mut icon, 2, 2, size - 4, size - 4, [229, 57, 53, 255]);

        let tx = (size - text_w) / 2;
        let ty = (size - text_h) / 2;
        draw_bitmap_text(&mut icon, &label, tx, ty, glyph_scale, [255, 255, 255, 255]);
        Some(icon)
    }
}

fn alpha_bounds(img: &image::RgbaImage, min_alpha: u8) -> Option<(u32, u32, u32, u32)> {
    let (w, h) = img.dimensions();
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut found = false;

    for y in 0..h {
        for x in 0..w {
            if img.get_pixel(x, y)[3] >= min_alpha {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }

    found.then_some((min_x, min_y, max_x, max_y))
}

fn trim_icon_padding(img: &image::RgbaImage) -> image::RgbaImage {
    let (w, h) = img.dimensions();
    // Desktop app icons often include drop-shadow padding (~15-20% per side); crop to solid
    // foreground bounds so the tray glyph fills its small 16-24px slot.
    let Some((min_x, min_y, max_x, max_y)) =
        alpha_bounds(img, 160).or_else(|| alpha_bounds(img, 1))
    else {
        return img.clone();
    };

    if min_x == 0 && min_y == 0 && max_x + 1 == w && max_y + 1 == h {
        return img.clone();
    }

    let bw = max_x - min_x + 1;
    let bh = max_y - min_y + 1;
    let side = bw.max(bh);
    let cx = min_x + bw / 2;
    let cy = min_y + bh / 2;
    let x0 = cx.saturating_sub(side / 2).min(w.saturating_sub(side));
    let y0 = cy.saturating_sub(side / 2).min(h.saturating_sub(side));
    let crop_w = side.min(w - x0);
    let crop_h = side.min(h - y0);

    image::imageops::crop_imm(img, x0, y0, crop_w, crop_h).to_image()
}

fn blend_pixel(icon: &mut RgbaIcon, x: i32, y: i32, color: [u8; 4]) {
    if x < 0 || y < 0 || x >= icon.width as i32 || y >= icon.height as i32 {
        return;
    }
    let idx = ((y as u32 * icon.width + x as u32) * 4) as usize;
    let src_a = f32::from(color[3]) / 255.0;
    if src_a <= 0.0 {
        return;
    }
    let dst_a = f32::from(icon.rgba[idx + 3]) / 255.0;
    let out_a = src_a + dst_a * (1.0 - src_a);
    if out_a <= 0.0 {
        return;
    }
    for c in 0..3 {
        let src_c = f32::from(color[c]);
        let dst_c = f32::from(icon.rgba[idx + c]);
        let out_c = (src_c * src_a + dst_c * dst_a * (1.0 - src_a)) / out_a;
        icon.rgba[idx + c] = out_c.round().clamp(0.0, 255.0) as u8;
    }
    icon.rgba[idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn draw_rounded_pill(icon: &mut RgbaIcon, x0: i32, y0: i32, w: i32, h: i32, color: [u8; 4]) {
    if w <= 0 || h <= 0 {
        return;
    }
    let r = (h.min(w) as f32) / 2.0;
    let cy = (y0 as f32) + (h as f32) / 2.0;
    let left_cx = (x0 as f32) + r;
    let right_cx = (x0 as f32) + (w as f32) - r;

    for y in y0..(y0 + h) {
        let py = (y as f32) + 0.5;
        let dy = py - cy;
        for x in x0..(x0 + w) {
            let px = (x as f32) + 0.5;
            let dx = if px < left_cx {
                left_cx - px
            } else if px > right_cx {
                px - right_cx
            } else {
                0.0
            };
            let dist = (dx * dx + dy * dy).sqrt();
            let coverage = (r - dist + 0.5).clamp(0.0, 1.0);
            if coverage > 0.0 {
                let mut c = color;
                c[3] = (f32::from(color[3]) * coverage).round().clamp(0.0, 255.0) as u8;
                blend_pixel(icon, x, y, c);
            }
        }
    }
}

/// 5x7 bitmap glyphs for digits `0`..`9` and `+`.
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '6' => [
            0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
        ],
        '+' => [
            0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000,
        ],
        _ => [0; 7],
    }
}

fn measure_text_width(text: &str, scale: u32) -> u32 {
    let chars = text.chars().count() as u32;
    if chars == 0 {
        return 0;
    }
    let glyph_w = 5 * scale;
    let gap = scale;
    chars * glyph_w + (chars - 1) * gap
}

fn draw_bitmap_text(icon: &mut RgbaIcon, text: &str, x0: i32, y0: i32, scale: u32, color: [u8; 4]) {
    let s = scale as i32;
    let mut cursor_x = x0;
    for ch in text.chars() {
        let rows = glyph_5x7(ch);
        for (ry, bits) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (bits >> (4 - rx)) & 1 == 1 {
                    for sy in 0..s {
                        for sx in 0..s {
                            blend_pixel(
                                icon,
                                cursor_x + rx * s + sx,
                                y0 + (ry as i32) * s + sy,
                                color,
                            );
                        }
                    }
                }
            }
        }
        cursor_x += 6 * s;
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "unit test assertions")]
mod tests {
    use super::*;
    use crate::protocol::messaging::unread::MuteControlEvent;

    fn make_thread(id: &str, unread_ids: &[&str], marked_unread: bool) -> Thread {
        let mut t = Thread {
            id: id.to_string(),
            name: format!("Thread {id}"),
            ..Thread::default()
        };
        t.unread.unread_ids = unread_ids.iter().map(|s| (*s).to_string()).collect();
        t.unread.marked_unread = marked_unread;
        t.unread.fresh = true;
        t
    }

    #[test]
    fn parses_start_hidden_and_profile_flags() {
        assert!(!parse_start_hidden_flag(&[
            "--api-port".into(),
            "8080".into()
        ]));
        assert!(parse_start_hidden_flag(&["--start-hidden".into()]));
        assert!(parse_start_hidden_flag(&[
            "--profile".into(),
            "acc2".into(),
            "--hidden".into()
        ]));

        assert_eq!(parse_profile_arg(&[]), None);
        assert_eq!(
            parse_profile_arg(&["--profile".into(), "work".into()]),
            Some("work".to_string())
        );
        assert_eq!(
            parse_profile_arg(&["--profile=personal".into()]),
            Some("personal".to_string())
        );
    }

    #[test]
    fn formats_badge_labels_and_tooltips() {
        assert_eq!(format_badge_label(0), None);
        assert_eq!(format_badge_label(1), Some("1".into()));
        assert_eq!(format_badge_label(99), Some("99".into()));
        assert_eq!(format_badge_label(100), Some("99+".into()));

        assert_eq!(format_tray_tooltip(None, 0), "AloLite");
        assert_eq!(
            format_tray_tooltip(Some("acc2"), 5),
            "AloLite (acc2) — 5 tin nhắn chưa đọc"
        );
        assert_eq!(
            format_tray_tooltip(None, 120),
            "AloLite — 99+ tin nhắn chưa đọc"
        );
    }

    #[test]
    fn unread_tracker_excludes_muted_and_hidden_and_counts_marked_unread() {
        let mut tracker = UnreadBadgeTracker::new();
        let mut settings = AppSettings::default();
        settings.muted_threads.insert("t_muted_perm".into(), -1);
        settings.muted_threads.insert("t_muted_temp".into(), 2_000);
        settings.muted_threads.insert("t_muted_expired".into(), 500);
        settings.hidden_threads.insert("t_hidden".into());

        let mut t_pres_hidden = make_thread("t_pres_hidden", &["10"], false);
        t_pres_hidden.presentation.hidden = true;

        let threads = vec![
            make_thread("t_normal", &["100", "101"], false), // +2
            make_thread("t_marked", &[], true),              // +1 (marked_unread with 0 ids)
            make_thread("t_both", &["200", "201"], true),    // +2 (unread_ids takes precedence)
            make_thread("t_muted_perm", &["300", "301"], false), // excluded
            make_thread("t_muted_temp", &["400"], false),    // excluded at t=1000
            make_thread("t_muted_expired", &["500"], false), // +1 at t=1000 (mute expired)
            make_thread("t_hidden", &["600", "601"], false), // excluded
            t_pres_hidden,                                   // excluded
        ];

        tracker.seed_from_snapshot(&threads, &settings);
        assert_eq!(tracker.total_unread_at(1_000), 6);
        assert_eq!(tracker.next_mute_expiry(1_000), Some(2_000));

        // After temp mute expires at t=3000, t_muted_temp starts counting (+1 => 7).
        assert_eq!(tracker.total_unread_at(3_000), 7);
        assert_eq!(tracker.next_mute_expiry(3_000), None);
    }

    #[test]
    fn unread_tracker_handles_partial_updates_mute_events_mark_read_and_stale_polls() {
        let mut tracker = UnreadBadgeTracker::new();
        let settings = AppSettings::default();
        tracker.seed_from_snapshot(&[make_thread("t1", &["10"], false)], &settings);
        assert_eq!(tracker.total_unread_at(1_000), 1);

        // Partial WS update for t2 must preserve t1's unread count.
        let count = tracker.apply_event(&CoreEvent::ThreadsUpdated(vec![make_thread(
            "t2",
            &["20", "21"],
            false,
        )]));
        assert_eq!(count, Some(3));

        // Muting t2 removes its 2 unread messages from the badge.
        let count = tracker.apply_event(&CoreEvent::MuteEventsReceived(vec![MuteControlEvent {
            thread_id: "t2".into(),
            is_group: false,
            muted: true,
            muted_until: None,
            settings_until: Some(-1),
        }]));
        assert_eq!(count, Some(1));

        // Unmuting t2 restores its 2 unread messages.
        let count = tracker.apply_event(&CoreEvent::MuteEventsReceived(vec![MuteControlEvent {
            thread_id: "t2".into(),
            is_group: false,
            muted: false,
            muted_until: None,
            settings_until: None,
        }]));
        assert_eq!(count, Some(3));

        // Reading t2 locally advances last_seen_id to 21 and clears it.
        assert_eq!(tracker.mark_thread_read("t2", None), 1);

        // Stale non-fresh poll containing old IDs <= 21 must NOT resurrect t2's badge.
        let mut stale = make_thread("t2", &["20", "21"], false);
        stale.unread.fresh = false;
        assert_eq!(
            tracker.apply_event(&CoreEvent::ThreadsUpdated(vec![stale])),
            Some(1)
        );

        // Newer message ID 22 DOES increment the badge.
        let mut newer = make_thread("t2", &["22"], false);
        newer.unread.fresh = false;
        assert_eq!(
            tracker.apply_event(&CoreEvent::ThreadsUpdated(vec![newer])),
            Some(2)
        );

        // Marking t3 unread adds 1.
        assert_eq!(tracker.mark_thread_unread("t3", true), 3);

        // SessionExpired and LoggedOut clear everything including muted/hidden state.
        assert_eq!(
            tracker.apply_event(&CoreEvent::SessionExpired("expired".into())),
            Some(0)
        );
        assert_eq!(tracker.apply_event(&CoreEvent::LoggedOut), Some(0));
    }

    #[test]
    fn account_switch_clears_previous_account_muted_and_hidden_sets() {
        let mut tracker = UnreadBadgeTracker::new();
        let mut settings = AppSettings::default();
        settings.muted_threads.insert("shared_group".into(), -1);
        settings.hidden_threads.insert("hidden_id".into());
        tracker.seed_from_snapshot(&[make_thread("shared_group", &["10"], false)], &settings);
        assert_eq!(tracker.total_unread(), 0);

        // Switching to Account B with the same thread ID must NOT inherit Account A's mute/hide.
        let count = tracker.apply_event(&CoreEvent::AccountSwitched {
            uin: "222".into(),
            name: "Account B".into(),
            avatar: None,
            threads: vec![
                make_thread("shared_group", &["10"], false),
                make_thread("hidden_id", &["20"], false),
            ],
            contact_aliases: HashMap::new(),
        });
        assert_eq!(count, Some(2));
    }

    #[test]
    fn app_settings_missing_minimize_to_tray_defaults_to_true() {
        let parsed: AppSettings = serde_json::from_str("{}").expect("deserialize default json");
        assert!(parsed.minimize_to_tray);
    }

    #[test]
    fn badge_icon_compositor_renders_tray_and_overlay_icons() {
        let img = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 104, 255, 255]));
        let mut png_bytes = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png_bytes), ImageFormat::Png)
            .expect("encode synthetic png");

        let comp = BadgeIconCompositor::from_png_bytes(&png_bytes, 64).expect("decode png");
        let clean = comp.tray_icon_for_count(0);
        assert_eq!(clean, comp.base_icon());

        let badged = comp.tray_icon_for_count(7);
        assert_eq!(badged.width, 64);
        assert_eq!(badged.height, 64);
        assert_ne!(badged.rgba, clean.rgba);

        let badged_99_plus = comp.tray_icon_for_count(150);
        assert_ne!(badged_99_plus.rgba, badged.rgba);

        // Small target_size must clamp safely without panicking.
        let tiny = BadgeIconCompositor::from_png_bytes(&png_bytes, 8).expect("decode tiny");
        assert_eq!(tiny.base_icon().width, 16);
        let _ = tiny.tray_icon_for_count(150);

        assert!(BadgeIconCompositor::overlay_badge_for_count(0).is_none());
        let overlay = BadgeIconCompositor::overlay_badge_for_count(12).expect("overlay");
        assert_eq!(overlay.width, 32);
        assert_eq!(overlay.height, 32);
        assert!(overlay
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[0] > 200 && px[3] > 200));
    }

    #[test]
    fn badge_icon_compositor_trims_transparent_and_shadow_padding() {
        let mut img = image::RgbaImage::from_pixel(128, 128, image::Rgba([0, 0, 0, 0]));
        // Outer soft shadow (alpha < 160) around a centered 80x80 opaque icon.
        for y in 12..116 {
            for x in 12..116 {
                img.put_pixel(x, y, image::Rgba([0, 0, 0, 80]));
            }
        }
        for y in 24..104 {
            for x in 24..104 {
                img.put_pixel(x, y, image::Rgba([37, 99, 235, 255]));
            }
        }
        let mut png_bytes = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png_bytes), ImageFormat::Png)
            .expect("encode padded png");

        let comp = BadgeIconCompositor::from_png_bytes(&png_bytes, 64).expect("decode padded png");
        let base = comp.base_icon();
        assert_eq!(base.width, 64);
        assert_eq!(base.height, 64);
        // Corner pixel should now be the opaque blue icon, not transparent/shadow margin.
        assert!(base.rgba[3] > 200);
        assert!(base.rgba[2] > 200);
    }
}
