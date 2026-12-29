use std::path::Path;

#[test]
fn zalo_lite_svg_logo_renders_valid_256x256_icon() {
    let icon = zalo_rust::gui::load_app_icon().expect("app_icon.svg must rasterize via resvg");
    assert_eq!(icon.width, 256);
    assert_eq!(icon.height, 256);
    assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    let opaque_pixels = icon
        .rgba
        .chunks_exact(4)
        .filter(|px| px[3] > 200)
        .count();
    assert!(
        opaque_pixels > 30_000,
        "rendered logo should have substantial opaque area, got {opaque_pixels}"
    );
}

#[test]
fn zalo_lite_png_and_ico_assets_are_valid_for_windows_and_linux_packaging() {
    let png_path = Path::new("src/assets/app_icon.png");
    let png_img = image::open(png_path).expect("src/assets/app_icon.png must decode");
    assert_eq!(png_img.width(), 256);
    assert_eq!(png_img.height(), 256);

    let ico = std::fs::read("src/assets/app_icon.ico").expect("src/assets/app_icon.ico must exist");
    assert!(ico.len() >= 22, "ICO file too short");
    assert_eq!(u16::from_le_bytes([ico[0], ico[1]]), 0);
    assert_eq!(u16::from_le_bytes([ico[2], ico[3]]), 1);
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    assert!(count >= 4, "ICO should contain multiple icon sizes, got {count}");
}

#[test]
fn zalo_lite_display_name_is_applied_to_packaging_and_windows_pe_metadata() {
    let build_rs = std::fs::read_to_string("build.rs").expect("read build.rs");
    assert!(build_rs.contains(r#"("ProductName", "Zalo Lite")"#));
    assert!(build_rs.contains(r#"("FileDescription", "Zalo Lite Native Desktop Client")"#));

    let desktop =
        std::fs::read_to_string("packaging/linux/ctdozlite.desktop").expect("read .desktop");
    assert!(desktop.contains("Name=Zalo Lite"));
    assert!(desktop.contains("StartupWMClass=ctdozlite"));
}

#[test]
#[ignore]
fn regen_app_icons_from_svg() {
    let icon = zalo_rust::gui::load_app_icon().expect("rasterize app_icon.svg");
    let rgba_img = image::RgbaImage::from_raw(icon.width, icon.height, icon.rgba)
        .expect("build RgbaImage");
    rgba_img
        .save("src/assets/app_icon.png")
        .expect("write src/assets/app_icon.png");
    let landing_png = Path::new("ctdozlite_landing/assets/app_icon.png");
    if landing_png.parent().is_some_and(Path::exists) {
        rgba_img
            .save(landing_png)
            .expect("write ctdozlite_landing/assets/app_icon.png");
    }

    // Build standard multi-size PNG-in-ICO (16, 24, 32, 48, 64, 128, 256)
    let sizes: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
    let mut png_blobs: Vec<(u32, Vec<u8>)> = Vec::with_capacity(sizes.len());
    for s in sizes {
        let resized = if s == 256 {
            rgba_img.clone()
        } else {
            image::imageops::resize(&rgba_img, s, s, image::imageops::FilterType::Lanczos3)
        };
        let mut buf = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(resized)
            .write_to(&mut buf, image::ImageFormat::Png)
            .expect("encode png slice");
        png_blobs.push((s, buf.into_inner()));
    }

    let count = png_blobs.len() as u16;
    let mut ico = Vec::new();
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&count.to_le_bytes());
    let mut offset = 6u32 + (count as u32) * 16u32;
    for (s, blob) in &png_blobs {
        let dim = if *s >= 256 { 0u8 } else { *s as u8 };
        ico.push(dim);
        ico.push(dim);
        ico.push(0);
        ico.push(0);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(blob.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += blob.len() as u32;
    }
    for (_, blob) in &png_blobs {
        ico.extend_from_slice(blob);
    }
    std::fs::write("src/assets/app_icon.ico", &ico).expect("write src/assets/app_icon.ico");
}
