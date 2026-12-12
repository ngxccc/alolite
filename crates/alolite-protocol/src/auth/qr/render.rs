use anyhow::{bail, Result};

use super::types::QrLogin;

pub fn render_terminal(q: &QrLogin) -> Result<String> {
    use qrcode::render::unicode::Dense1x2;

    if q.payload().is_none() {
        return render_terminal_png(q, 88);
    }

    let payload = q
        .payload()
        .ok_or_else(|| anyhow::anyhow!("missing QR payload to render"))?;
    let code = qrcode::QrCode::new(payload.as_bytes())
        .map_err(|e| anyhow::anyhow!("QR encode failed: {e:?}"))?;
    Ok(code
        .render::<Dense1x2>()
        .quiet_zone(true)
        .module_dimensions(1, 1)
        .min_dimensions(25, 25)
        .build())
}

fn render_terminal_png(q: &QrLogin, cols: u32) -> Result<String> {
    let (w, h, rgba) = q.rgba()?;
    let scale = (w.max(1)).div_ceil(cols.max(1));
    let out_w = (w / scale).max(1) as usize;
    let out_h_px = (h / scale).max(2);

    let mut art = String::new();
    let at = |x: u32, y: u32| -> bool {
        let sx = (x * scale).min(w - 1);
        let sy = (y * scale).min(h - 1);
        let idx = ((sy * w + sx) * 4) as usize;
        rgba.get(idx).copied().unwrap_or(255) < 128
    };

    let mut y = 0;
    while y + 1 < out_h_px {
        for x in 0..out_w as u32 {
            let top = at(x, y);
            let bottom = at(x, y + 1);
            art.push(match (top, bottom) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        art.push('\n');
        y += 2;
    }
    Ok(art)
}

pub fn save_png(q: &QrLogin, path: impl AsRef<std::path::Path>) -> Result<()> {
    use base64::{engine::general_purpose::STANDARD as B64, Engine};
    let Some(b64) = q.base64_png.as_deref() else {
        bail!("missing QR PNG image to save");
    };
    let raw = B64.decode(b64.trim())?;
    std::fs::write(path.as_ref(), raw)?;
    Ok(())
}
