//! A Git snapshot travels between two berths while the engine prepares the workspace.
use podbag_ui::ui::Ui;
use podbag_ui::{Image, ImageData, Rect, rgb};
use std::sync::OnceLock;

struct Art {
    quay: Image,
    hoist: Image,
    snapshot: Image,
    solid: Image,
}

fn art() -> &'static Art {
    static ART: OnceLock<Art> = OnceLock::new();
    ART.get_or_init(|| Art {
        quay: Image::png(include_bytes!("../../../assets/sandbox/quay.png")).expect("quay"),
        hoist: Image::png(include_bytes!("../../../assets/sandbox/hoist.png")).expect("hoist"),
        snapshot: Image::png(include_bytes!("../../../assets/sandbox/snapshot.png"))
            .expect("snapshot"),
        solid: Image::register(ImageData::new(1, 1, vec![255; 4]).expect("solid pixel")),
    })
}

pub(super) fn paint(ui: &mut Ui, x: f32, y: f32, w: f32, seconds: f32) -> f32 {
    const SOURCE: f32 = 360.;
    const TARGET: f32 = 537.;
    // Keep both berths in view on narrow windows and reveal the coastline on wider ones.
    let width = w.min(1080.);
    let scale = (width / 490.).min(1.).max(width / 900.);
    let height = 252. * scale;
    let left = x + (w - width) / 2.;
    let origin = left + (width - 900. * scale) / 2.;
    let rect =
        |xx, yy, ww, hh| Rect::new(origin + xx * scale, y + yy * scale, ww * scale, hh * scale);

    // One cycle: reach for the crate, lift, travel, set down, then return empty.
    let phase = (seconds / 4.8).fract();
    let ease = |a: f32, b: f32| {
        let t = ((phase - a) / (b - a)).clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let travel = ease(0.30, 0.56) - ease(0.84, 1.);
    let trolley = SOURCE + (TARGET - SOURCE) * travel;
    let reach = ease(0., 0.13) - ease(0.16, 0.30) + ease(0.56, 0.70) - ease(0.74, 0.84);
    let hook = 99. + 69. * reach;
    let art = art();
    ui.p.clip(Rect::new(left, y, width, height), |p| {
        p.image(art.quay, rect(0., 0., 900., 252.));
        for (i, length) in [28., 19., 13., 8.].into_iter().enumerate() {
            let drift = (seconds * 1.3 + i as f32 * 1.9).sin();
            let reflection = rect(
                703. - length / 2. + drift * 5.,
                164. + i as f32 * 4.,
                length,
                1.,
            );
            p.image_tinted(
                art.solid,
                reflection,
                rgb(0xffcfaa).with_alpha(0.38 + drift * 0.14),
            );
        }
        for offset in [-11., 11.] {
            p.image_tinted(
                art.solid,
                rect(trolley + offset, 77., 1.6, hook - 77.),
                rgb(0x374357),
            );
        }
        p.image(art.hoist, rect(trolley - 21., 62., 42., 21.));
        p.image_tinted(art.solid, rect(trolley - 20., hook, 40., 4.), rgb(0xeab477));
        for offset in [-20., 18.] {
            p.image_tinted(
                art.solid,
                rect(trolley + offset, hook, 2., 6.),
                rgb(0xa87159),
            );
        }
        if phase < 0.13 {
            p.image(art.snapshot, rect(SOURCE - 30., 173., 60., 34.));
        } else if phase < 0.72 {
            p.image(art.snapshot, rect(trolley - 30., hook + 5., 60., 34.));
        } else {
            // The receiving lift stores the crate below deck as the next snapshot rises.
            let unload = ease(0.78, 0.98);
            p.clip(rect(280., 100., 330., 105.), |p| {
                p.image(
                    art.snapshot,
                    rect(TARGET - 30., 173. + 34. * unload, 60., 34.),
                );
                p.image(
                    art.snapshot,
                    rect(SOURCE - 30., 207. - 34. * unload, 60., 34.),
                );
            });
        }
    });
    height
}
