package main

import (
	"bytes"
	"encoding/base64"
	"image"
	"image/color"
	_ "image/gif"
	"image/png"
	"strings"

	"github.com/disintegration/imaging"
)

func (p *page) logoBytes(raw string) []byte {
	if prefix, data, ok := strings.Cut(raw, ";base64,"); ok && (prefix == "data:image/png" || prefix == "data:image/jpeg" || prefix == "data:image/webp") {
		b, e := base64.StdEncoding.DecodeString(data)
		if e != nil || len(b) > 8<<20 {
			fail(invalid("Invalid logo data."))
		}
		return b
	}
	data, e := (destinations{media: true}).fetch(p.ctx, raw, 8<<20)
	if e != nil {
		fail(invalid(p.t("error_saving_logo")))
	}
	return data
}
func shrink(img image.Image, size int) *image.NRGBA {
	if img.Bounds().Dx() <= size && img.Bounds().Dy() <= size {
		return imaging.Clone(img)
	}
	return imaging.Fit(img, size, size, imaging.Lanczos)
}
func (m *mediaChanges) storePNG(dir string, img image.Image) string {
	var buf bytes.Buffer
	fail(png.Encode(&buf, img))
	return m.put(dir, ".png", &buf)
}
func distance(a, b uint8) int { return max(int(a)-int(b), int(b)-int(a)) }
func background(c color.NRGBA) bool {
	return c.A > 230 && max(c.R, c.G, c.B)-min(c.R, c.G, c.B) < 18 && (c.R > 225 || c.R < 30)
}

// Remove only a uniform border connected to the outside of an icon. Interior
// white and black details survive, as do colorful and transparent backgrounds.
func clearBorder(img *image.NRGBA) {
	width, height := img.Bounds().Dx(), img.Bounds().Dy()
	start := img.NRGBAAt(0, 0)
	if !background(start) {
		return
	}
	matches := func(c color.NRGBA) bool {
		return c.A > 230 && max(distance(c.R, start.R), distance(c.G, start.G), distance(c.B, start.B)) < 23
	}
	for _, p := range []image.Point{{width - 1, 0}, {width - 1, height - 1}, {0, height - 1}} {
		if !matches(img.NRGBAAt(p.X, p.Y)) {
			return
		}
	}
	seen := make([]bool, width*height)
	q := []int{}
	push := func(x, y int) {
		if x < 0 || y < 0 || x >= width || y >= height {
			return
		}
		i := y*width + x
		if !seen[i] && matches(img.NRGBAAt(x, y)) {
			seen[i] = true
			q = append(q, i)
		}
	}
	for x := range width {
		push(x, 0)
		push(x, height-1)
	}
	for y := range height {
		push(0, y)
		push(width-1, y)
	}
	for i := 0; i < len(q); i++ {
		x, y := q[i]%width, q[i]/width
		push(x+1, y)
		push(x-1, y)
		push(x, y+1)
		push(x, y-1)
	}
	if len(q)*100 >= width*height*99 {
		return
	}
	for _, idx := range q {
		img.Pix[idx*4+3] = 0
	}
}

// The original with dark lettering belongs on a light background.
func nativeTheme(sub row) string {
	if sub["logo_text_color"] == "dark" {
		return "light"
	}
	return "dark"
}
func themedLogo(img *image.NRGBA) (string, *image.NRGBA) {
	dark, light, opaque := 0, 0, 0
	for i := 0; i < len(img.Pix); i += 4 {
		px := img.Pix[i : i+4]
		if px[3] < 100 {
			continue
		}
		opaque++
		if max(px[0], px[1], px[2])-min(px[0], px[1], px[2]) > 36 {
			continue
		}
		if px[0] < 97 {
			dark++
		} else if px[0] > 165 {
			light++
		}
	}
	if opaque == 0 || max(dark, light)*5 < opaque || min(dark, light)*3 >= max(dark, light) || opaque*4 >= len(img.Pix) {
		return "", nil
	}
	theme := "dark"
	if light > dark {
		theme = "light"
	}
	variant := imaging.Clone(img)
	for i := 0; i < len(variant.Pix); i += 4 {
		px := variant.Pix[i : i+4]
		if max(px[0], px[1], px[2])-min(px[0], px[1], px[2]) <= 36 {
			px[0] = 255 - px[0]
			px[1] = 255 - px[1]
			px[2] = 255 - px[2]
		}
	}
	return theme, variant
}
func (m *mediaChanges) storeLogo(b []byte, remove bool) row {
	source, _ := readPicture(b, true)
	img := shrink(source, 512)
	out := row{"logo_text_color": nil, "logo_variant": nil}
	if remove {
		clearBorder(img)
		if theme, variant := themedLogo(img); variant != nil {
			out["logo_text_color"] = theme
			out["logo_variant"] = m.storePNG("", variant)
		}
	}
	out["logo"] = m.storePNG("", img)
	return out
}
