package main

import (
	"bytes"
	"image"
	"image/color"
	"image/draw"
	"image/png"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"
)

func TestLogoThemeAndBorder(t *testing.T) {
	icon := image.NewNRGBA(image.Rect(0, 0, 24, 24))
	paint := func(r image.Rectangle, c color.Color) {
		draw.Draw(icon, r, &image.Uniform{C: c}, image.Point{}, draw.Src)
	}
	paint(icon.Bounds(), color.White)
	paint(image.Rect(4, 4, 20, 20), color.Black)
	paint(image.Rect(11, 11, 13, 13), color.White)
	red := color.NRGBA{255, 0, 0, 255}
	paint(image.Rect(6, 6, 9, 9), red)
	if _, v := themedLogo(icon); v != nil {
		t.Fatal("opaque backing inverted")
	}
	clearBorder(icon)
	if icon.NRGBAAt(0, 0).A != 0 || icon.NRGBAAt(11, 11).A != 255 {
		t.Fatal("border removal damaged a detail")
	}
	which, variant := themedLogo(icon)
	if which != "dark" || variant == nil || variant.NRGBAAt(5, 5).R != 255 || variant.NRGBAAt(7, 7) != red || icon.NRGBAAt(5, 5).R != 0 {
		t.Fatal("wrong variant")
	}
	paint(icon.Bounds(), color.White)
	clearBorder(icon)
	if icon.NRGBAAt(0, 0).A == 0 {
		t.Fatal("erased uniform logo")
	}
	paint(icon.Bounds(), red)
	clearBorder(icon)
	if icon.NRGBAAt(0, 0) != red {
		t.Fatal("erased colored backing")
	}
}

func TestPrivateMediaAuditAndRepair(t *testing.T) {
	c := apiFixture(t)
	p := transferFixture(t, c.app.root, c.app.db, 1)
	other := transferFixture(t, c.app.root, c.app.db, 2)
	m := &mediaChanges{root: p.uploadRoot()}
	defer m.close()
	img := image.NewNRGBA(image.Rect(0, 0, 1830, 128))
	for i := range img.Pix {
		if i%4 == 3 {
			img.Pix[i] = 255
		} else {
			img.Pix[i] = byte(i * i % 251)
		}
	}
	var b bytes.Buffer
	if e := png.Encode(&b, img); e != nil {
		t.Fatal(e)
	}
	pic := m.storePicture(b.Bytes(), "origin.png", false, true)
	clone := m.cloneImage(p, pic)
	if clone["path"] == pic["path"] {
		t.Fatal("new clone shares original")
	}
	var sid, one, two int
	p.write(func(u *unit) {
		sid = u.saveSub(nil, sampleSubscription())
		one = u.save("subscription_uploaded_images", 0, merge(pic, row{"subscription_id": sid, "sort_order": 1}))
		two = u.save("subscription_uploaded_images", 0, merge(clone, row{"subscription_id": sid, "sort_order": 2}))
	})
	m.commit(p)
	p.rowIn = row{"subscriptionId": sid, "imageIds": []int{two, one}}
	other.rowIn = p.rowIn
	if capture(other.sortMedia) == nil {
		t.Fatal("foreign reorder")
	}
	p.sortMedia()
	p.read(func(u *unit) {
		if integer(u.owned("subscription_uploaded_images", one)["sort_order"]) != 2 {
			t.Fatal("reorder")
		}
	})
	p.rowIn = row{"subscriptionId": sid, "imageIds": []int{one, one}}
	if capture(p.sortMedia) == nil {
		t.Fatal("duplicate reorder")
	}
	audit := func() row { return obj(p.mediaMaintenance("scan_subscription_images")["audit"]) }
	if a := audit(); integer(a["orphan_files"])+integer(a["missing_variant_files"])+integer(a["missing_original_rows"]) != 0 {
		t.Fatal("bad initial audit")
	}
	dead := privateMedia + "missing.jpg"
	huge := privateMedia + "excess.jpg"
	write := func(name string, data []byte) {
		if e := os.WriteFile(filepath.Join(p.app.root, name), data, 0600); e != nil {
			t.Fatal(e)
		}
	}
	write(huge, make([]byte, b.Len()+80))
	p.write(func(u *unit) {
		u.save("subscription_uploaded_images", one, row{"thumbnail_path": dead})
		u.save("subscription_uploaded_images", two, row{"preview_path": huge})
	})
	if a := audit(); integer(a["missing_variant_files"]) != 1 || integer(a["oversized_variants"]) != 1 {
		t.Fatal("missing or oversized file not reported")
	}
	p.w = httptest.NewRecorder()
	p.generateVariants()
	if a := audit(); integer(a["missing_variant_files"]) != 0 {
		t.Fatal("missing variant left unrepaired")
	}
	p.mediaMaintenance("reuse_oversized_subscription_image_variants")
	if _, e := os.Stat(filepath.Join(p.app.root, huge)); !os.IsNotExist(e) {
		t.Fatal("excess not reclaimed")
	}
	name := privateMedia + "orphan.png"
	write(name, b.Bytes())
	write(privateMedia+"notes.txt", []byte("do not remove"))
	if n := integer(audit()["orphan_files"]); n < 1 {
		t.Fatal("orphan was not reported")
	}
	if _, e := os.Stat(filepath.Join(p.app.root, name)); e != nil {
		t.Fatal("audit changed files")
	}
	p.mediaMaintenance("cleanup_subscription_image_orphans")
	if a := audit(); integer(a["orphan_files"])+integer(a["missing_variant_files"])+integer(a["oversized_variants"])+integer(a["missing_original_rows"]) != 0 {
		t.Fatal("unexpected repair result")
	}
	for _, file := range []string{privateMedia + "notes.txt", str(pic["path"]), str(clone["path"])} {
		if _, e := os.Stat(filepath.Join(p.app.root, file)); e != nil {
			t.Fatal("unrelated file removed")
		}
	}
}
