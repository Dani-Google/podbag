"""Unit tests for release.py: the snapshots it needs, how it crops them, and the facts the
video shows, in each language.

usage: python3 -m unittest discover -s dev/docs -p 'test_*.py'
"""

import importlib.util
import os
import re
import struct
import subprocess
import tempfile
import unittest
import xml.etree.ElementTree as ET
from html import unescape
from pathlib import Path

HERE = Path(os.path.dirname(os.path.abspath(__file__)))
REPO = HERE.parents[1]

spec = importlib.util.spec_from_file_location("release", HERE / "release.py")
release = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release)

LANGS = list(release.WORDS)
SVG_NS = "{http://www.w3.org/2000/svg}"


def png_size(data):
    """Width and height from a PNG's IHDR chunk."""
    assert data[:8] == b"\x89PNG\r\n\x1a\n", "not a PNG"
    return struct.unpack(">II", data[16:24])


def strings(value):
    """Every string in a nested list, tuple or dict of words."""
    if isinstance(value, str):
        return [value]
    if isinstance(value, dict):
        value = list(value.values())
    return [s for v in value for s in strings(v)]


class Shots(unittest.TestCase):
    def test_missing_shots_are_named(self):
        with tempfile.TemporaryDirectory() as d:
            (Path(d) / "views-image-layers-en-dark.png").write_bytes(b"")
            with self.assertRaises(SystemExit) as e:
                release.load_shots(Path(d), "en")
            msg = str(e.exception)
            self.assertIn("views-kubernetes-clusters-en-dark", msg)
            self.assertNotIn("views-image-layers-en-dark", msg)

    def test_a_picture_shared_by_two_names_is_named_once(self):
        with tempfile.TemporaryDirectory() as d:
            with self.assertRaises(SystemExit) as e:
                release.load_shots(Path(d), "en")
            self.assertEqual(str(e.exception).count("views-vm-sleeping-en-dark"), 1)

    def test_present_shots_are_found_by_their_video_name(self):
        with tempfile.TemporaryDirectory() as d:
            for stem in release.stems("ko").values():
                (Path(d) / f"{stem}.png").write_bytes(b"")
            shots = release.load_shots(Path(d), "ko")
            self.assertEqual(shots["clusters"], Path(d) / "views-kubernetes-clusters-ko-dark.png")
            self.assertEqual(shots["sleep-card"], shots["sleep-page"])

    def test_pictures_carry_their_language(self):
        # The snapshots example names views by language, and other pictures only when they
        # are not English.
        self.assertEqual(release.stems("en")["images"], "images-dark")
        self.assertEqual(release.stems("ko")["images"], "images-ko-dark")
        self.assertEqual(release.stems("en")["layers"], "views-image-layers-en-dark")
        self.assertEqual(release.stems("ko")["layers"], "views-image-layers-ko-dark")

    def test_every_view_is_one_the_snapshots_example_draws(self):
        example = (REPO / "desktop/examples/snapshots.rs").read_text()
        for base in set(release.SHOTS.values()):
            if base.startswith("views-"):
                self.assertIn(f'"{base[len("views-"):]}"', example, base)
            else:
                self.assertIn(f'name: "{base}"', example, base)

    def test_picture_settings_belong_to_pictures_in_use(self):
        # A stale entry would draw a picture nobody uses, or miss the one that needs it.
        for name in release.SHOT_ENV:
            self.assertIn(name, release.SHOTS)

    def test_crop_gives_the_asked_width_and_box_ratio(self):
        with tempfile.TemporaryDirectory() as d:
            src = Path(d) / "src.png"
            subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i",
                            "color=c=red:s=400x200", "-frames:v", "1", str(src)], check=True)
            png = release.crop(src, (0, 0, 200, 100), 300)
            self.assertEqual(png_size(png), (300, 150))

    def test_image_is_a_png_data_uri(self):
        svg = release.image(b"x", 1, 2, 3, 4)
        self.assertIn('href="data:image/png;base64,eA=="', svg)
        self.assertIn('width="3.0" height="4.0"', svg)

    def test_boxes_stay_above_the_status_bar(self):
        # The status bar shows the mock engine's version, not podbag's.
        for name, (x, y, w, h) in release.BOXES.items():
            self.assertLessEqual(y + h, 772, name)
            self.assertLessEqual(x + w, 1200, name)

    def test_a_language_moves_only_the_marks_its_pictures_move(self):
        ko = release.words("ko")["marks"]
        self.assertEqual(ko["files"][1], (831, 350, 192, 30))
        for name, marks in release.MARKS.items():
            if name != "files":
                self.assertEqual(ko[name], marks, name)
        self.assertEqual(release.words("en")["marks"], release.MARKS)


class Facts(unittest.TestCase):
    def test_scenes_cover_90_seconds(self):
        ends = [0.0] + [e for _, _, e in release.SCENES]
        starts = [s for _, s, _ in release.SCENES]
        self.assertEqual(starts, ends[:-1])
        self.assertEqual(release.SCENES[-1][2], 90)
        self.assertEqual(release.T, 90.0)

    def test_the_version_is_the_crate_version(self):
        cargo = (REPO / "Cargo.toml").read_text()
        self.assertRegex(cargo, rf'\nversion = "{re.escape(release.VERSION)}"')

    def test_numbers_are_matched_whole(self):
        notes = "## v0.4.0\nfrom 725 MB to 337 MB, 1.4 s"
        self.assertEqual(release.numbers_not_in(["725 MB", "337 MB", "podbag 0.4.0"], notes), [])
        self.assertEqual(release.numbers_not_in(["37 MB"], notes), ["37"])
        self.assertEqual(release.numbers_not_in(["podbag 0.4.1"], notes), ["0.4.1"])
        self.assertEqual(release.numbers_not_in(["1 s"], notes), ["1"])

    def test_changelog_section_stops_at_the_next_release(self):
        notes = release.changelog_section(release.VERSION)
        self.assertTrue(notes.startswith(f"## v{release.VERSION}"))
        self.assertNotIn("## v0.4.1", notes)

    def test_install_lines_are_the_readme_lines(self):
        for lang in LANGS:
            readme = (REPO / ("README.md" if lang == "en" else f"README.{lang}.md")).read_text()
            for line, note in zip(release.INSTALL, release.WORDS[lang]["install"]):
                self.assertRegex(readme, rf"{re.escape(line)}\s+# {re.escape(note)}\n", lang)

    def test_every_language_says_every_line(self):
        en = release.WORDS["en"]
        for lang in LANGS:
            words = release.WORDS[lang]
            self.assertEqual(set(words), set(en), lang)
            self.assertEqual(set(words["captions"]),
                             {name for name, _, _ in release.SCENES} - {"intro", "outro"})
            self.assertEqual(set(words["swarm"]), set(en["swarm"]), lang)
            for key, value in en.items():
                if not isinstance(value, str):
                    self.assertEqual(len(words[key]), len(value), f"{lang} {key}")

    def test_cri_chips_are_in_the_changelog(self):
        notes = release.changelog_section(release.VERSION)
        for chip in strings(release.CRI_CHIPS):
            self.assertIn(chip, notes)

    def test_wide_letters_take_a_whole_em(self):
        self.assertAlmostEqual(release.em("가나"), 2.0)
        self.assertAlmostEqual(release.em("ab"), 2 * 0.56)
        self.assertAlmostEqual(release.em("ab", release.MONO), 2 * 0.62)

    def test_captions_fit_the_frame(self):
        for lang in LANGS:
            for scene in release.WORDS[lang]["captions"].values():
                for title, line in scene:
                    self.assertLessEqual(release.em(title) * 26 * 1.1, 760, title)
                    self.assertLessEqual(release.em(line) * 15, 760, line)

    def test_dashboard_rows_fit_the_terminal(self):
        _, _, w, _ = release.TUI
        for lang in LANGS:
            ui = release.app_labels(lang)
            for keys, size, gap in ((ui["image_keys"], release.TUI_SIZE, 12),
                                    (ui["fkeys"], 10.5, 10)):
                _, xs = release.key_chips(None, keys, 0, 0, size=size, gap=gap)
                x, width = xs[-1]
                self.assertLessEqual(x + width, w - 32, lang)

    def test_each_language_has_its_own_video(self):
        self.assertEqual(release.video_path("en"), REPO / "docs/media/release-0.5.0.mp4")
        self.assertEqual(release.video_path("ko"), REPO / "docs/media/release-0.5.0-ko.mp4")


SNAP = None
SVG = {}


def setUpModule():
    """The video in each language, built once from blank pictures of the right sizes."""
    global SNAP
    SNAP = tempfile.TemporaryDirectory()
    for lang in LANGS:
        for name, stem in release.stems(lang).items():
            height = int(release.SHOT_ENV.get(name, {}).get("PODBAG_SNAPSHOT_HEIGHT", 800))
            subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "lavfi", "-i",
                            f"color=c=gray:s=2400x{height * 2}", "-frames:v", "1",
                            f"{SNAP.name}/{stem}.png"], check=True)
        SVG[lang] = release.build(release.load_shots(Path(SNAP.name), lang), lang)


def tearDownModule():
    SNAP.cleanup()


def drawn_texts(lang, samples=True):
    """The texts the video draws; without samples, only those outside example data (files,
    output, the dashboard's rows)."""
    out = []

    def walk(el, inside):
        inside = inside or el.get("data-sample") == "1"
        if el.tag == f"{SVG_NS}text" and (samples or not inside):
            out.append(unescape("".join(el.itertext())))
        for child in el:
            walk(child, inside)

    walk(ET.fromstring(SVG[lang]), False)
    return out


class Drawn(unittest.TestCase):
    """What the built video really draws."""

    def test_drawn_numbers_come_from_the_changelog(self):
        for lang in LANGS:
            texts = drawn_texts(lang, samples=False)
            self.assertIn(f"podbag {release.VERSION}", texts)
            claims = [t for t in texts if t not in release.INSTALL]
            self.assertEqual(release.numbers_not_in(claims, release.changelog_section(release.VERSION)),
                             [], lang)

    def test_drawn_flags_are_cli_arguments(self):
        # A flag must be an argument's field or long name of the CLI. This does not check
        # which subcommand owns it, nor short flags or argument order.
        args = "".join((REPO / p).read_text() for p in ("src/bin/podbag/args.rs",
                                                        "src/bin/podbag/control/kube.rs"))
        for lang in LANGS:
            flags = [f for t in drawn_texts(lang) for f in re.findall(r"--([a-z][a-z-]*)", t)]
            self.assertIn("runtime", flags)
            for flag in flags:
                field = flag.replace("-", "_")
                self.assertRegex(args, rf"(\b{field}\s*:|long\s*=\s*\"{flag}\")", flag)

    def test_dashboard_labels_are_the_dashboards_own(self):
        for lang in LANGS:
            drawn = set(drawn_texts(lang))
            ui = release.app_labels(lang)
            for _, label in ui["image_keys"] + ui["fkeys"]:
                self.assertIn(label, drawn, lang)

    def test_each_video_draws_its_own_words(self):
        # A scene that still reads English words would show them in the Korean video.
        en, ko = (set(strings(release.WORDS[lang])) for lang in ("en", "ko"))
        en |= set(strings(release.app_labels("en")))
        ko |= set(strings(release.app_labels("ko")))
        drawn = set(drawn_texts("ko"))
        self.assertIn(release.WORDS["ko"]["captions"]["images"][0][0], drawn)
        self.assertEqual(sorted(drawn & (en - ko)), [])

    def test_app_pictures_are_not_shrunk(self):
        # App text is drawn for a 1:1 window; below 0.9 of that size it stops being readable.
        for lang in LANGS:
            root = ET.fromstring(SVG[lang])
            seen = set()
            for g in root.iter(f"{SVG_NS}g"):
                clip = g.get("clip-path", "")
                if clip.startswith("url(#clip-"):
                    name = clip[len("url(#clip-"):-1]
                    img = next(g.iter(f"{SVG_NS}image"))
                    scale = float(img.get("width")) * 1.6 / release.BOXES[name][2]
                    self.assertGreaterEqual(scale, 0.9, f"{lang} {name}")
                    seen.add(name)
            self.assertEqual(seen, set(release.SHOTS), lang)

    def test_marks_are_not_clipped_by_their_picture(self):
        for lang in LANGS:
            root = ET.fromstring(SVG[lang])
            marks = 0
            for g in root.iter(f"{SVG_NS}g"):
                if g.get("clip-path"):
                    inside = [r for r in g.iter(f"{SVG_NS}rect")
                              if r.get("stroke") == release.C["accent"]]
                    self.assertEqual(inside, [], g.get("clip-path"))
            for r in root.iter(f"{SVG_NS}rect"):
                marks += r.get("stroke") == release.C["accent"]
            self.assertGreaterEqual(marks, sum(len(v) for v in release.MARKS.values()), lang)


if __name__ == "__main__":
    unittest.main()
