//! Decode untrusted uploads with strict dimension and concurrency limits.
use crate::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, RgbaImage, imageops::FilterType,
};
use std::io::Cursor;
pub static IMAGE_DECODER: Mutex<()> = Mutex::new(());
pub fn read_picture(data: &[u8], logo: bool) -> Result<(DynamicImage, &'static str)> {
    let bad = || invalid("Unsupported image format or dimensions.");
    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(|_| bad())?;
    let kind = match reader.format() {
        Some(ImageFormat::Png) => "png",
        Some(ImageFormat::Jpeg) => "jpeg",
        Some(ImageFormat::WebP) => "webp",
        Some(ImageFormat::Gif) if logo => "gif",
        _ => return Err(invalid("Expected a PNG, JPEG or WebP image.")),
    };
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8000);
    limits.max_image_height = Some(8000);
    limits.max_alloc = Some(256 << 20);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| bad())?;
    let (w, h) = decoder.dimensions();
    if w == 0
        || h == 0
        || w > 8000
        || h > 8000
        || w * h > 40_000_000
        || decoder.total_bytes() > 256 << 20
    {
        return Err(bad());
    }
    let orientation = decoder.orientation().ok();
    let mut img = DynamicImage::from_decoder(decoder).map_err(|_| invalid("Invalid image."))?;
    if let Some(o) = orientation {
        img.apply_orientation(o)
    }
    Ok((img, kind))
}

pub fn encode_picture(
    img: &DynamicImage,
    limit: u32,
) -> Result<(Vec<u8>, &'static str, DynamicImage)> {
    let small = if img.width() > limit || img.height() > limit {
        img.resize(limit, limit, FilterType::Triangle)
    } else {
        img.clone()
    };
    let alpha = small.color().has_alpha() && small.to_rgba8().pixels().any(|p| p[3] != 255);
    if alpha {
        return Ok((png(&small.to_rgba8())?, "png", small));
    }
    let mut buf = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 88)
        .encode_image(&small.to_rgb8())
        .map_err(|_| invalid("Image conversion failed."))?;
    Ok((buf, "jpeg", small))
}

pub fn png(img: &RgbaImage) -> Result<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png)
        .map_err(|_| invalid("Image conversion failed."))?;
    Ok(out.into_inner())
}

pub fn shrink(img: &DynamicImage, size: u32) -> RgbaImage {
    if img.width() <= size && img.height() <= size {
        img.to_rgba8()
    } else {
        img.resize(size, size, FilterType::Lanczos3).into_rgba8()
    }
}

fn spread(c: &image::Rgba<u8>) -> u8 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

/// Only flood-fill a neutral background connected to all four corners.
/// The white or black interior of a logo must retain its contrast.
pub fn clear_border(img: &mut RgbaImage) {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return;
    }
    let start = *img.get_pixel(0, 0);
    if start[3] <= 230 || spread(&start) >= 18 || (30..=225).contains(&start[0]) {
        return;
    }
    let matches = |c: &image::Rgba<u8>| c[3] > 230 && (0..3).all(|i| c[i].abs_diff(start[i]) < 23);
    if [(w - 1, 0), (w - 1, h - 1), (0, h - 1)]
        .iter()
        .any(|&(x, y)| !matches(img.get_pixel(x, y)))
    {
        return;
    }
    let mut seen = vec![false; (w * h) as usize];
    let mut q = Vec::new();
    let mut push = |q: &mut Vec<(u32, u32)>, x: u32, y: u32| {
        let idx = (y * w + x) as usize;
        if !seen[idx] && matches(img.get_pixel(x, y)) {
            seen[idx] = true;
            q.push((x, y))
        }
    };
    for x in 0..w {
        push(&mut q, x, 0);
        push(&mut q, x, h - 1)
    }
    for y in 0..h {
        push(&mut q, 0, y);
        push(&mut q, w - 1, y)
    }
    let mut i = 0;
    while i < q.len() {
        let (x, y) = q[i];
        i += 1;
        if x > 0 {
            push(&mut q, x - 1, y)
        }
        if x + 1 < w {
            push(&mut q, x + 1, y)
        }
        if y > 0 {
            push(&mut q, x, y - 1)
        }
        if y + 1 < h {
            push(&mut q, x, y + 1)
        }
    }
    if q.len() * 100 >= (w * h) as usize * 99 {
        return;
    }
    for (x, y) in q {
        img.get_pixel_mut(x, y)[3] = 0
    }
}

pub fn themed_logo(img: &RgbaImage) -> Option<(&'static str, RgbaImage)> {
    let (mut dark, mut light, mut opaque) = (0usize, 0usize, 0usize);
    for px in img.pixels() {
        if px[3] < 100 {
            continue;
        }
        opaque += 1;
        if spread(px) > 36 {
            continue;
        }
        if px[0] < 97 {
            dark += 1
        } else if px[0] > 165 {
            light += 1
        }
    }
    if opaque == 0
        || dark.max(light) * 5 < opaque
        || dark.min(light) * 3 >= dark.max(light)
        || opaque * 4 >= img.len()
    {
        return None;
    }
    let mut variant = img.clone();
    for px in variant.pixels_mut() {
        if spread(px) <= 36 {
            for k in 0..3 {
                px[k] = 255 - px[k]
            }
        }
    }
    Some((if light > dark { "light" } else { "dark" }, variant))
}

impl MediaChanges {
    pub fn store_png(&mut self, dir: &str, img: &RgbaImage) -> Result<String> {
        self.put(dir, "png", &*png(img)?)
    }

    pub fn store_logo(&mut self, data: &[u8], remove: bool) -> Result<J> {
        let _permit = IMAGE_DECODER.lock();
        let (src, _) = read_picture(data, true)?;
        let mut img = shrink(&src, 512);
        let mut out = json!({"logo_text_color": null, "logo_variant": null});
        if remove {
            clear_border(&mut img);
            if let Some((theme, variant)) = themed_logo(&img) {
                out["logo_text_color"] = theme.into();
                out["logo_variant"] = self.store_png("", &variant)?.into()
            }
        }
        out["logo"] = self.store_png("", &img)?.into();
        Ok(out)
    }

    pub fn store_icon(&mut self, data: &[u8], dir: &str, size: u32) -> Result<String> {
        let _permit = IMAGE_DECODER.lock();
        let (img, _) = read_picture(data, true)?;
        Ok(format!(
            "{LOGO_FOLDER}{}",
            self.store_png(dir, &shrink(&img, size))?
        ))
    }

    pub fn store_picture(
        &mut self,
        mut data: Vec<u8>,
        filename: &str,
        compress: bool,
        check_ext: bool,
    ) -> Result<J> {
        let _permit = IMAGE_DECODER.lock();
        let (mut src, mut kind) = read_picture(&data, false)?;
        let ext = extension(filename);
        if check_ext && ext != kind && !(kind == "jpeg" && ext == "jpg") {
            return Err(invalid("Image contents do not match filename."));
        }
        let mut actual = false;
        if compress {
            let (bytes, k, small) = encode_picture(&src, 2200)?;
            if bytes.len() < data.len() {
                data = bytes;
                kind = k;
                src = small;
                actual = true
            }
        }
        let path = format!(
            "{LOGO_FOLDER}{}",
            self.put("subscription-media", kind, data.as_slice())?
        );
        let mut record = json!({
            "path": path,
            "file_name": basename(&path),
            "original_name": safe_filename(filename,&format!("image.{kind}")),
            "mime_type": format!("image/{kind}"),
            "width": src.width(),
            "height": src.height(),
            "file_size": data.len(),
            "compressed": i64::from(actual)
        });
        let size = data.len();
        drop(data);
        record.extend_from(self.variants(src, path, size)?);
        Ok(record)
    }

    pub fn variants(
        &mut self,
        mut src: DynamicImage,
        mut path: String,
        mut best: usize,
    ) -> Result<J> {
        let mut record = json!({});
        for (col, size) in [("preview_path", 1600), ("thumbnail_path", 420)] {
            if src.width() > size || src.height() > size {
                let (bytes, k, small) = encode_picture(&src, size)?;
                if bytes.len() < best {
                    path = format!(
                        "{LOGO_FOLDER}{}",
                        self.put("subscription-media", k, bytes.as_slice())?
                    );
                    best = bytes.len();
                    src = small
                }
            }
            record[col] = json!(path);
        }
        Ok(record)
    }
}

impl Page<'_> {
    pub fn logo_bytes(&self, raw: &str) -> Result<Vec<u8>> {
        if let Some((prefix, encoded)) = raw.split_once(";base64,")
            && matches!(
                prefix,
                "data:image/png" | "data:image/jpeg" | "data:image/webp"
            )
        {
            return STANDARD
                .decode(encoded)
                .ok()
                .filter(|v| v.len() <= 8 << 20)
                .ok_or_else(|| invalid("Invalid logo data."));
        }
        Destinations::media()
            .fetch(raw, 8 << 20)
            .map_err(|_| invalid(self.t("error_saving_logo")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_enclosed_details() {
        let white = image::Rgba([255, 255, 255, 255]);
        let black = image::Rgba([0, 0, 0, 255]);
        let mut img = RgbaImage::from_pixel(16, 16, white);
        for y in 4..12 {
            for x in 4..12 {
                img.put_pixel(x, y, black)
            }
        }
        img.put_pixel(7, 7, white);
        clear_border(&mut img);
        assert_eq!(img.get_pixel(0, 0)[3], 0);
        assert_eq!(*img.get_pixel(7, 7), white);
        let (theme, variant) = themed_logo(&img).unwrap();
        assert_eq!(theme, "dark");
        assert_eq!(*variant.get_pixel(7, 7), black)
    }
}
