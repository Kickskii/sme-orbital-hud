use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
        let ico_path = out_dir.join("sme_orbital_hud.ico");
        write_app_icon(&ico_path).expect("failed to generate app icon");

        if has_resource_compiler() {
            let mut res = winres::WindowsResource::new();
            res.set_icon(ico_path.to_str().expect("utf8 ico path"));
            res.set_manifest(
                r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0" xmlns:asmv3="urn:schemas-microsoft-com:asm.v3">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false" />
      </requestedPrivileges>
    </security>
  </trustInfo>
  <asmv3:application>
    <asmv3:windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </asmv3:windowsSettings>
  </asmv3:application>
</assembly>"#,
            );
            let _ = res.compile();
        }
    }
}

fn has_resource_compiler() -> bool {
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let candidates: &[&str] = if target_env == "msvc" {
        &["rc.exe"]
    } else {
        &["windres.exe", "x86_64-w64-mingw32-windres.exe"]
    };
    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths) {
            for bin in candidates {
                if dir.join(bin).exists() {
                    return true;
                }
            }
        }
    }
    target_env == "msvc"
}

fn write_app_icon(path: &PathBuf) -> std::io::Result<()> {
    const W: usize = 32;
    const H: usize = 32;
    let mut pixels = vec![[0u8; 4]; W * H];

    for y in 0..H {
        for x in 0..W {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            if rounded_rect_contains(fx, fy, 1.0, 1.0, 30.0, 30.0, 6.0) {
                let is_border = !rounded_rect_contains(fx, fy, 2.5, 2.5, 27.0, 27.0, 4.5);
                let mut col = if is_border {
                    [72, 74, 86, 255]
                } else {
                    [22, 22, 26, 255]
                };

                // Header accent bar (Studio Pro steel blue)
                if (5.0..=27.0).contains(&fx) && (6.0..=9.5).contains(&fy) {
                    col = [208, 142, 91, 255]; // BGRA for #5B8ED0
                }

                // 3x2 mini hardware key grid
                for r in 0..2 {
                    for c in 0..3 {
                        let kx = 5.5 + c as f32 * 7.5;
                        let ky = 13.5 + r as f32 * 6.5;
                        if (kx..=kx + 6.0).contains(&fx) && (ky..=ky + 4.5).contains(&fy) {
                            col = if r == 0 && c == 1 {
                                [208, 142, 91, 255]
                            } else {
                                [215, 204, 198, 255]
                            };
                        }
                    }
                }
                pixels[y * W + x] = col;
            }
        }
    }

    let pixel_bytes = W * H * 4;
    let and_mask_bytes = (W / 8) * H;
    let dib_size = 40 + pixel_bytes + and_mask_bytes;
    let mut buf = Vec::with_capacity(6 + 16 + dib_size);

    // ICONDIR
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    // ICONDIRENTRY
    buf.push(W as u8);
    buf.push(H as u8);
    buf.push(0);
    buf.push(0);
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&32u16.to_le_bytes());
    buf.extend_from_slice(&(dib_size as u32).to_le_bytes());
    buf.extend_from_slice(&22u32.to_le_bytes());
    // BITMAPINFOHEADER
    buf.extend_from_slice(&40u32.to_le_bytes());
    buf.extend_from_slice(&(W as i32).to_le_bytes());
    buf.extend_from_slice(&((H * 2) as i32).to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&32u16.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
    buf.extend_from_slice(&[0u8; 16]);

    // Bottom-up BGRA rows
    for y in (0..H).rev() {
        for x in 0..W {
            buf.extend_from_slice(&pixels[y * W + x]);
        }
    }
    buf.resize(buf.len() + and_mask_bytes, 0);
    fs::write(path, buf)
}

fn rounded_rect_contains(px: f32, py: f32, rx: f32, ry: f32, rw: f32, rh: f32, rad: f32) -> bool {
    if px < rx || px > rx + rw || py < ry || py > ry + rh {
        return false;
    }
    let cx = if px < rx + rad {
        rx + rad
    } else if px > rx + rw - rad {
        rx + rw - rad
    } else {
        return true;
    };
    let cy = if py < ry + rad {
        ry + rad
    } else if py > ry + rh - rad {
        ry + rh - rad
    } else {
        return true;
    };
    (px - cx).powi(2) + (py - cy).powi(2) <= rad * rad
}
