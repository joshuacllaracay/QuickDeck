//! Embeds the icon and version details in the EXE.

#[path = "src/icon.rs"]
mod icon;

use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=src/icon.rs");
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let path = PathBuf::from(env::var_os("OUT_DIR").expect("set by Cargo")).join("quickdeck.ico");
    fs::write(&path, ico(&[16, 20, 24, 32, 48, 64, 256])).expect("write icon");
    let mut res = winresource::WindowsResource::new();
    res.set_icon(path.to_str().expect("UTF-8 path"));
    res.set("ProductName", "QuickDeck");
    res.set("FileDescription", "QuickDeck");
    res.compile()
        .expect("compile Windows resources (needs the Windows SDK)");
}

/// An ICO file holding uncompressed 32-bit images.
fn ico(sizes: &[u32]) -> Vec<u8> {
    let images: Vec<Vec<u8>> = sizes.iter().map(|s| bitmap(*s)).collect();
    let mut out = Vec::new();
    for v in [0u16, 1, sizes.len() as u16] {
        out.extend(v.to_le_bytes());
    }
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (size, image) in sizes.iter().zip(&images) {
        let side = if *size >= 256 { 0 } else { *size as u8 };
        out.extend([side, side, 0, 0, 1, 0, 32, 0]);
        out.extend((image.len() as u32).to_le_bytes());
        out.extend(offset.to_le_bytes());
        offset += image.len() as u32;
    }
    out.extend(images.concat());
    out
}

fn bitmap(size: u32) -> Vec<u8> {
    let mut out = Vec::new();
    // BITMAPINFOHEADER; the height counts the colour and mask planes together.
    for v in [40, size, size * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    let rgba = icon::render(size);
    for row in rgba.chunks_exact(size as usize * 4).rev() {
        for px in row.as_chunks::<4>().0 {
            out.extend([px[2], px[1], px[0], px[3]]);
        }
    }
    let mask_row = size.div_ceil(32) * 4;
    out.resize(out.len() + (mask_row * size) as usize, 0);
    out
}
