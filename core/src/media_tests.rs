use super::*;
use fixture::{isolated, service};
use image::{Rgba, RgbaImage};

#[test]
fn themed_icons_preserve_opaque_backing_and_internal_color() {
    let white = Rgba([255, 255, 255, 255]);
    let black = Rgba([0, 0, 0, 255]);
    let red = Rgba([255, 0, 0, 255]);
    let mut img = RgbaImage::from_fn(24, 24, |x, y| match (x, y) {
        (6..=8, 6..=8) => red,
        (11..=12, 11..=12) => white,
        (4..=19, 4..=19) => black,
        _ => white,
    });
    assert!(themed_logo(&img).is_none());
    clear_border(&mut img);
    assert_eq!(img[(0, 0)][3], 0);
    assert_eq!(img[(11, 11)], white);
    let (theme, variant) = themed_logo(&img).expect("variant for transparent logo");
    assert_eq!(theme, "dark");
    assert_eq!(variant[(5, 5)], white);
    assert_eq!(variant[(7, 7)], red);
    assert_eq!(img[(5, 5)], black);
    for color in [red, white] {
        let mut uniform = RgbaImage::from_pixel(24, 24, color);
        clear_border(&mut uniform);
        assert_eq!(uniform[(0, 0)], color);
    }
}

#[test]
fn private_media_repair_preserves_originals_and_unrelated_files() -> Result<()> {
    let (_dir, app, _) = service()?;
    let req = Req::internal();
    let mut p = isolated(&app, &req, 1)?;
    let mut other = isolated(&app, &req, 2)?;
    let img = RgbaImage::from_fn(1830, 128, |x, y| {
        let n = (x * 4 + y * 7320) % 251;
        Rgba([
            (n * n % 251) as u8,
            ((n + 1) * (n + 1) % 251) as u8,
            ((n + 2) * (n + 2) % 251) as u8,
            255,
        ])
    });
    let bytes = png(&img)?;
    let mut media = MediaChanges::new(&app);
    let pic = media.store_picture(bytes.clone(), "origin.png", false, true)?;
    let copy = media.clone_image(&app, &pic)?;
    assert_ne!(pic["path"], copy["path"]);
    let (id, one, two) = p.write(|u| {
        let id = u.save_sub(&J::Null, &agent_tests::sample())?;
        let add = |image: &J, order: i64| {
            u.save(
                "subscription_uploaded_images",
                0,
                &image
                    .clone()
                    .merge(json!({"subscription_id": id, "sort_order": order})),
            )
        };
        Ok((id, add(&pic, 1)?, add(&copy, 2)?))
    })?;
    media.commit(&app);
    p.input = json!({"subscriptionId": id, "imageIds": [two, one]});
    other.input = p.input.clone();
    assert!(other.sort_media().is_err());
    p.sort_media()?;
    let saved = p.read(|u| u.owned("subscription_uploaded_images", one))?;
    assert_eq!(saved["sort_order"], 2);
    p.input["imageIds"] = json!([one, one]);
    assert!(p.sort_media().is_err());

    let audit = || -> Result<J> {
        Ok(p.media_maintenance("scan_subscription_images")?
            .take_key("audit"))
    };
    let healthy = |a: &J| {
        for key in [
            "orphan_files",
            "missing_variant_files",
            "oversized_variants",
            "missing_original_rows",
        ] {
            assert_eq!(a[key], 0, "{key}");
        }
    };
    healthy(&audit()?);
    let missing = format!("{PRIVATE_MEDIA}missing.jpg");
    let huge = format!("{PRIVATE_MEDIA}excess.jpg");
    fs::write(app.root.join(&huge), vec![0; bytes.len() + 80])?;
    p.write(|u| {
        u.save(
            "subscription_uploaded_images",
            one,
            &json!({"thumbnail_path": missing}),
        )?;
        u.save(
            "subscription_uploaded_images",
            two,
            &json!({"preview_path": huge}),
        )?;
        Ok(())
    })?;
    let bad = audit()?;
    assert_eq!(bad["missing_variant_files"], 1);
    assert_eq!(bad["oversized_variants"], 1);
    p.generate_variants()?;
    assert_eq!(audit()?["missing_variant_files"], 0);
    p.media_maintenance("reuse_oversized_subscription_image_variants")?;
    assert!(!app.root.join(&huge).try_exists()?);
    let orphan = app.root.join(format!("{PRIVATE_MEDIA}orphan.png"));
    let notes = app.root.join(format!("{PRIVATE_MEDIA}notes.txt"));
    fs::write(&orphan, &bytes)?;
    fs::write(&notes, b"keep")?;
    assert!(audit()?["orphan_files"].i() >= 1);
    assert!(orphan.try_exists()?);
    p.media_maintenance("cleanup_subscription_image_orphans")?;
    healthy(&audit()?);
    assert_eq!(fs::read(notes)?, b"keep");
    for img in [&pic, &copy] {
        assert_eq!(fs::read(app.root.join(img["path"].s()))?, bytes);
    }
    Ok(())
}
