//! The guide illustrates a Git snapshot moving to its workspace berth.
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

pub(super) fn tutorial(ui: &mut Ui, frame: Rect, progress: f32) {
    let scale = (frame.w / 900.).max(frame.h / 252.);
    let seconds = progress * 3.5;
    const SOURCE: f32 = 360.;
    const TARGET: f32 = 537.;
    let origin = frame.x + (frame.w - 900. * scale) / 2.;
    let y = frame.y + (frame.h - 252. * scale) / 2.;
    let rect =
        |xx, yy, ww, hh| Rect::new(origin + xx * scale, y + yy * scale, ww * scale, hh * scale);

    // Reach for the crate, lift, travel and set it down.
    let phase = seconds / 4.8;
    let ease = |a: f32, b: f32| {
        let t = ((phase - a) / (b - a)).clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let travel = ease(0.30, 0.56);
    let trolley = SOURCE + (TARGET - SOURCE) * travel;
    let reach = ease(0., 0.13) - ease(0.16, 0.30) + ease(0.56, 0.70);
    let hook = 99. + 69. * reach;
    let art = art();
    ui.p.clip(frame, |p| {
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
            p.image(art.snapshot, rect(TARGET - 30., 173., 60., 34.));
        }
    });
}
