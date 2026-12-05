#!/usr/bin/env python3
"""The podbag 0.5.0 release video: docs/media/release-0.5.0.mp4 (English) and
release-0.5.0-ko.mp4 (Korean), 90 seconds on five features, with pictures of Podbag Desktop
drawn by its `snapshots` example (mock engine) and a drawing of the terminal dashboard.

Needs Rust (for the pictures), Google Chrome, Node.js 22 and ffmpeg.

usage: python3 dev/docs/release.py [--lang en|ko] [--shots DIR] [--stills DIR] [--video]

  --lang LANG   the language of the words and pictures (en)
  --shots DIR   use the pictures in DIR; without it, draw them into a temporary folder
  --stills DIR  write one frame per second into DIR, to look at
  --video       write docs/media/release-0.5.0.mp4, or release-0.5.0-<lang>.mp4
"""
import argparse
import base64
import json
import os
import re
import subprocess
import sys
import tempfile
import unicodedata
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from motion import (DARK as C, FILL_BOX_CENTRE, LANGS, MONO, REPO, Motion,  # noqa: E402
                    flow, icon_disk, icon_layers, icon_moon, logo, ping, render_video,
                    stroke, svg_doc, text)

VERSION = "0.5.0"
T = 90.0
W, H = 800, 450

# (scene, start, end) in seconds: no gaps, no overlaps.
SCENES = [("intro", 0, 8), ("images", 8, 23), ("kubernetes", 23, 38), ("compose", 38, 53),
          ("dashboard", 53, 68), ("sleep", 68, 83), ("outro", 83, 90)]

# The words each video shows. Each feature scene has two beats: (title, line under it).
# English from CHANGELOG v0.5.0; Korean from Desktop's and the terminal dashboard's labels.
WORDS = {
    "en": {
        "captions": {
            "images": [("Images, grouped by ID",
                        "The names and tags of one image sit on one row."),
                       ("See what each layer changed",
                        "Select a layer to see its files. Inspect a file to see its source layer.")],
            "kubernetes": [("Every cluster on one page",
                            "Create a local Kind cluster from Desktop, the CLI or the terminal dashboard."),
                           ("More of Kubernetes in podbag-cri",
                            "Checkpoints with CRIU, user namespaces, seccomp, AppArmor and SELinux.")],
            "compose": [("Docker Compose on the Podbag socket",
                         "On Linux and macOS. Install the Docker CLI and its Compose plugin first."),
                        ("Swarm from the Podbag CLI",
                         "A mixed Podbag and Docker Swarm on Linux. Tasks move when a worker is lost.")],
            "dashboard": [("A new terminal dashboard",
                           "Counts and details side by side. Actions sit beside their resources."),
                          ("Desktop workflows in the terminal",
                           "Run containers from images. Open models, extensions and builders. Use the mouse.")],
            "sleep": [("The Mac VM sleeps when idle",
                       "Desktop, the terminal dashboard and the tray say Sleep mode."),
                      ("Open connections no longer keep it on",
                       "An app may watch docker.sock. A request on it starts the VM and gets its answer.")],
        },
        "features": ["Image layers", "Kubernetes", "Compose and Swarm", "Terminal dashboard",
                     "Sleep mode"],
        "tagline": "Five things that are new",
        "experimental": "EXPERIMENTAL",
        "cri_note": "Podbag runs the pods of the local cluster, on the stock Kind node image.",
        "compose_path": ["Docker CLI and Compose", "Podbag socket"],
        "swarm": {"manager": "Manager", "worker": "Worker", "lost": "Lost"},
        "app": ["App", "watches the events"],
        "connected": "still connected",
        "request": "request",
        "answer": "answer",
        "install": ["Podbag Desktop", "the CLI only"],
        "outro_note": "Windows installer and downloads: podbag.dev",
    },
    "ko": {
        "captions": {
            "images": [("이미지 ID로 묶습니다",
                        "한 이미지의 이름과 태그가 한 줄에 모입니다."),
                       ("레이어마다 바뀐 파일",
                        "레이어를 고르면 파일이 보입니다. 파일을 고르면 그 파일의 레이어가 보입니다.")],
            "kubernetes": [("모든 클러스터를 한 페이지에서",
                            "Desktop, CLI, 터미널 대시보드에서 로컬 Kind 클러스터를 만듭니다."),
                           ("podbag-cri가 더 많은 쿠버네티스를 지원",
                            "CRIU 체크포인트, 사용자 네임스페이스, seccomp, AppArmor, SELinux.")],
            "compose": [("Podbag 소켓으로 Docker Compose",
                         "Linux와 macOS. 먼저 Docker CLI와 Compose 플러그인을 설치합니다."),
                        ("Podbag CLI로 Swarm 관리",
                         "Linux에서 Podbag과 Docker를 섞은 Swarm. 워커를 잃으면 작업이 옮겨 갑니다.")],
            "dashboard": [("새 터미널 대시보드",
                           "리소스 수와 상세 정보를 나란히 봅니다. 작업은 리소스 옆에 있습니다."),
                          ("Desktop 작업을 터미널에서",
                           "이미지로 컨테이너를 실행합니다. 모델, 확장 기능, 빌더를 엽니다. 마우스도 됩니다.")],
            "sleep": [("쉬는 Mac VM은 잠듭니다",
                       "Desktop, 터미널 대시보드, 트레이가 수면 모드라고 보여 줍니다."),
                      ("열린 연결이 VM을 깨워 두지 않습니다",
                       "앱이 docker.sock을 지켜봐도 VM은 잠듭니다. 요청이 오면 VM이 켜지고 답합니다.")],
        },
        "features": ["이미지 레이어", "쿠버네티스", "Compose와 Swarm", "터미널 대시보드", "수면 모드"],
        "tagline": "새로 바뀐 다섯 가지",
        "experimental": "실험 기능",
        "cri_note": "Podbag이 로컬 클러스터의 파드를 실행합니다. Kind 기본 노드 이미지를 씁니다.",
        "compose_path": ["Docker CLI와 Compose", "Podbag 소켓"],
        "swarm": {"manager": "매니저", "worker": "워커", "lost": "연결 끊김"},
        "app": ["앱", "이벤트를 지켜봄"],
        "connected": "연결 유지",
        "request": "요청",
        "answer": "응답",
        "install": ["Podbag Desktop", "CLI만"],
        "outro_note": "Windows 설치 프로그램과 다운로드: podbag.dev",
    },
}

# Kubernetes fields and commands that podbag-cri now takes, word for word from the changelog.
CRI_CHIPS = [["crictl checkpoint", "hostUsers: false", "mountPropagation: Bidirectional"],
             ["volumes[].image", "kubectl attach -it", "--runtime-handlers"]]

# Commands typed in the terminal boxes; every flag is checked against the CLI's arguments.
TERMINAL = {
    "kube": ["podbag kube create"],
    "kube-runtime": ["podbag kube create --runtime podbag"],
    "compose": ["podbag compose up -d", "podbag compose ps"],
    "swarm": ["podbag swarm init", "podbag node ls"],
}

# The README's install lines, word for word; each language's README has its own notes.
INSTALL = ["curl -fsSL https://podbag.dev/install.sh | PODBAG_DESKTOP=1 sh",
           "curl -fsSL https://podbag.dev/install.sh | sh"]

# Example files and output: sample data, not claims about podbag.
COMPOSE_FILE = ["services:", "  web:", "    image: nginx:alpine", '    ports: ["8080:80"]',
                "  db:", "    image: postgres:17"]
COMPOSE_OUT = ["✔ Container app-db-1   Started", "✔ Container app-web-1  Started"]


def video_path(lang):
    suffix = "" if lang == "en" else f"-{lang}"
    return REPO / f"docs/media/release-{VERSION}{suffix}.mp4"


def changelog_section(version):
    """CHANGELOG.md from `## v<version>` up to the next release's heading."""
    text = (REPO / "CHANGELOG.md").read_text()
    start = text.index(f"## v{version}")
    end = text.find("\n## ", start + 1)
    return text[start:end if end != -1 else len(text)]


def numbers_not_in(texts, notes):
    """The numbers in texts that notes does not have as whole numbers ("37" is not in
    "337", "0.4.1" is not in "0.4.0")."""
    missing = []
    for line in texts:
        for n in re.findall(r"\d+(?:\.\d+)*", line):
            if not re.search(rf"(?<![\d.]){re.escape(n)}(?!\d|\.\d)", notes):
                missing.append(n)
    return missing


def app_labels(lang):
    """The labels of Podbag Desktop and of the terminal dashboard in lang."""
    desktop = json.loads((REPO / f"desktop-core/i18n/{lang}.json").read_text())
    tui = json.loads((REPO / "src/bin/podbag/tui/labels.json").read_text())
    i = LANGS.index(lang)

    def t(key):
        return tui[key][i]

    return {
        "tiles": [t(f"nav.{k}") for k in ("containers", "images", "volumes", "networks")],
        "container_keys": [("x", t("action.stop")), ("l", t("action.logs")),
                           ("s", t("action.shell"))],
        "image_keys": [("p", t("action.pull")), ("R", t("run.button")),
                       ("I", t("terminal.imageDetails")), ("S", t("analysis.scan")),
                       ("F5", t("action.refresh"))],
        "fkeys": [("F6", t("nav.kubernetes")), ("F7", t("migration.title")),
                  ("F8", t("nav.tutorials")), ("F9", t("nav.settings")), ("F10", t("nav.models")),
                  ("F11", t("nav.extensions")), ("F12", t("settings.builders"))],
        "cols": {k: t(f"col.{k}") for k in ("name", "image", "size", "id", "ports")},
        "status": t("detail.status"),
        "tags": t("detail.tags"),
        "running": t("vm.containers"),
        "polling": t("terminal.polling"),
        "engine": t("settings.engine"),
        "run": {k: t(f"run.{k}") for k in ("title", "image", "name", "ports", "restart", "button")},
        "vm_running": desktop["vm.state.running"],
        "vm_sleeping": desktop["vm.state.standby"],
        "tray": [desktop["tray.vmSleeping"], desktop["tray.startVm"], desktop["tray.openTui"]],
    }


# Name in the video -> the picture `cargo run -p podbag-desktop --example snapshots` draws.
# Two names may show two parts of one picture.
SHOTS = {
    "images": "images",
    "layers": "views-image-layers",
    "files": "views-image-files",
    "clusters": "views-kubernetes-clusters",
    "sleep-page": "views-vm-sleeping",
    "sleep-card": "views-vm-sleeping",
}

# Pictures that need a taller window: their section opens below the fold.
SHOT_ENV = {}


def stems(lang):
    """The file name of each picture of SHOTS (dark). Views always carry their language; the
    other pictures only when it is not English (`images-dark`, `images-ko-dark`)."""
    return {name: f"{base}-{lang}-dark" if base.startswith("views-") or lang != "en"
            else f"{base}-dark" for name, base in SHOTS.items()}


def take_snapshots(out, lang):
    """Draws each picture of SHOTS into out, once. A name works as its own filter, so each run
    draws only that picture."""
    out.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, PODBAG_SNAPSHOT_LANGS=lang)
    env.setdefault("CARGO_TARGET_DIR", str(Path.home() / "podbag-target/native"))
    done = set()
    for name, stem in stems(lang).items():
        if stem in done:
            continue
        done.add(stem)
        subprocess.run(["cargo", "run", "-q", "-p", "podbag-desktop", "--example", "snapshots",
                        "--", str(out), stem], cwd=REPO, env=env | SHOT_ENV.get(name, {}),
                       check=True, stdout=subprocess.DEVNULL)


def load_shots(d, lang):
    """The picture for each name of SHOTS, or an exit that names every missing one."""
    names = stems(lang)
    shots = {name: d / f"{stem}.png" for name, stem in names.items()}
    missing = sorted({names[name] for name, path in shots.items() if not path.exists()})
    if missing:
        raise SystemExit(f"no picture in {d} for: {', '.join(missing)}")
    return shots


def crop(png, box, px_width):
    """The (x, y, w, h) box of a picture in its own pixels, px_width wide, as PNG bytes."""
    x, y, w, h = box
    return subprocess.run(["ffmpeg", "-loglevel", "error", "-i", str(png), "-vf",
                           f"crop={w}:{h}:{x}:{y},scale={px_width}:-2:flags=lanczos",
                           "-f", "image2pipe", "-c:v", "png", "-"],
                          check=True, capture_output=True).stdout


def image(data, x, y, w, h, cls=None, style=None):
    c = f' class="{cls}"' if cls else ""
    st = f' style="{style}"' if style else ""
    return (f'<image href="data:image/png;base64,{base64.b64encode(data).decode()}" '
            f'x="{x:.1f}" y="{y:.1f}" width="{w:.1f}" height="{h:.1f}"{c}{st}/>')


# The part of each picture the video shows, in the app's own units (the pictures are drawn at
# scale 2), and the boxes in it that light up. Every box stays above the status bar (y 772),
# which shows the mock engine's version.
SNAP_SCALE = 2
BOXES = {
    "images": (216, 40, 984, 420),
    "layers": (216, 40, 984, 300),
    "files": (216, 150, 984, 390),
    "clusters": (216, 40, 984, 330),
    "sleep-page": (300, 140, 820, 230),
    "sleep-card": (8, 676, 200, 88),
}
MARKS = {
    "images": [(238, 150, 345, 62)],
    "layers": [(236, 198, 378, 34), (628, 258, 552, 68)],
    "files": [(236, 240, 578, 34), (831, 350, 136, 30)],
    "clusters": [(898, 222, 120, 128), (1025, 54, 117, 32)],
    "sleep-page": [(657, 326, 102, 32)],
    "sleep-card": [(20, 686, 180, 22)],
}
# Where a language moves a mark. The Korean source layer button is wider.
MARKS_BY_LANG = {
    "ko": {"files": [(236, 240, 578, 34), (831, 350, 192, 30)]},
}
ZOOM = 1.04
TERM_BG = "#0b0c0f"


def words(lang):
    """The words of one language, with the marks of its pictures and the app's labels."""
    return (WORDS[lang] | {"marks": MARKS | MARKS_BY_LANG.get(lang, {})}
            | {"ui": app_labels(lang)})


def em(s, font=None):
    """About how many ems wide s is drawn: Hangul and other wide letters take a whole em."""
    narrow = 0.62 if font == MONO else 0.56
    return sum(1.0 if unicodedata.east_asian_width(ch) in "WF" else narrow for ch in s)


def beats(scene):
    """The two halves of a feature scene."""
    _, t0, t1 = next(x for x in SCENES if x[0] == scene)
    mid = (t0 + t1) / 2
    return (t0, mid), (mid, t1)


def sample(body):
    """A group of example data (files, output, the dashboard's rows): not a claim."""
    return f'<g data-sample="1">{body}</g>'


def caption(m, o, title, line, t0, t1):
    o.append(text(400, 50, title, 26, C["ink"], 800, "middle", cls=m.rise(t0 + 0.15, t1)))
    o.append(text(400, 78, line, 15, C["muted"], None, "middle", cls=m.rise(t0 + 0.45, t1)))


def chip(m, o, cx, y, label, t0, t1, font=None, size=14):
    w = em(label, font) * size + 28
    extra = {"font": font} if font else {}
    o.append(f'<g class="{m.rise(t0, t1)}"><rect x="{cx - w / 2:.1f}" y="{y}" width="{w:.1f}" '
             f'height="30" rx="15" fill="{C["panel2"]}" stroke="{C["line"]}"/>'
             + text(cx, y + 20, label, size, C["ink"], 600, "middle", **extra) + "</g>")
    return w


def chips(m, o, y, labels, t0, t1, step=0.15, font=None, size=14, gap=10):
    widths = [em(s, font) * size + 28 for s in labels]
    x = 400 - (sum(widths) + gap * (len(labels) - 1)) / 2
    for i, (label, w) in enumerate(zip(labels, widths)):
        chip(m, o, x + w / 2, y, label, t0 + i * step, t1, font, size)
        x += w + gap


def shot(m, o, shots, L, name, x, y, w, t0, t1, marks_at=()):
    """A cropped picture in a rounded frame, slowly zooming, with its MARKS lighting up at
    the given times."""
    bx, by, bw, bh = BOXES[name]
    k = w / bw
    h = bh * k
    data = crop(shots[name], tuple(v * SNAP_SCALE for v in BOXES[name]), round(w * 1.6 * ZOOM))
    clip = f"clip-{name}"
    zoom = m.frames([(0, "transform:scale(1)"), (t0, "transform:scale(1)"),
                     (t1, f"transform:scale({ZOOM})"), (T, f"transform:scale({ZOOM})")])
    # The picture and its marks zoom about the same point; only the picture is clipped, so
    # a mark near an edge stays whole.
    around = f"transform-box:view-box;transform-origin:{x + w / 2:.1f}px {y + h / 2:.1f}px"
    marks = ""
    for (mx, my, mw, mh), at in zip(L["marks"].get(name, []), marks_at):
        marks += (f'<rect class="{m.pop(at, t1)}" x="{x + (mx - bx) * k - 3:.1f}" '
                  f'y="{y + (my - by) * k - 3:.1f}" width="{mw * k + 6:.1f}" '
                  f'height="{mh * k + 6:.1f}" rx="7" fill="none" stroke="{C["accent"]}" '
                  f'stroke-width="2.5" style="{FILL_BOX_CENTRE}"/>')
    o.append(f'<g class="{m.rise(t0 + 0.3, t1, dy=18)}">'
             f'<clipPath id="{clip}"><rect x="{x}" y="{y:.1f}" width="{w}" height="{h:.1f}" '
             f'rx="10"/></clipPath>'
             f'<g clip-path="url(#{clip})"><g class="{zoom}" style="{around}">'
             + image(data, x, y, w, h) + "</g></g>"
             f'<rect x="{x}" y="{y:.1f}" width="{w}" height="{h:.1f}" rx="10" fill="none" '
             f'stroke="{C["line"]}"/>'
             f'<g class="{zoom}" style="{around}">{marks}</g></g>')
    return h


def terminal(m, o, x, y, w, lines, t0, t1, size=13, cps=32):
    """A terminal box whose commands type themselves one after another. Returns its height
    and the time the last command is typed."""
    row = size * 1.9
    h = row * len(lines) + 22
    o.append(f'<g class="{m.rise(t0, t1)}"><rect x="{x}" y="{y}" width="{w}" height="{h:.1f}" '
             f'rx="10" fill="{TERM_BG}" stroke="{C["line"]}"/>')
    at = t0 + 0.5
    for i, line in enumerate(lines):
        ty = y + 11 + row * i + row * 0.68
        o.append(text(x + 18, ty, "$", size, C["accent"], 700, font=MONO))
        o.append(text(x + 36, ty, line, size, C["ink"], font=MONO))
        cover = len(line) * size * 0.62 + 8
        dur = min(2.4, len(line) / cps)
        typing = m.frames([(0, "transform:scaleX(1)"),
                           (at, f"transform:scaleX(1);animation-timing-function:steps({len(line)},end)"),
                           (at + dur, "transform:scaleX(0)"), (T, "transform:scaleX(0)")])
        o.append(f'<rect class="{typing}" x="{x + 34}" y="{ty - size:.1f}" width="{cover:.1f}" '
                 f'height="{size * 1.5:.1f}" fill="{TERM_BG}" '
                 f'style="transform-box:fill-box;transform-origin:100% 50%"/>')
        at += dur + 0.5
    o.append("</g>")
    return h, at


def box(x, y, w, h, fill=None, stroke_color=None, rx=10, extra=""):
    return (f'<rect x="{x:.1f}" y="{y:.1f}" width="{w:.1f}" height="{h:.1f}" rx="{rx}" '
            f'fill="{fill or C["panel"]}" stroke="{stroke_color or C["line"]}"{extra}/>')


def scene_intro(m, o, L):
    _, t0, t1 = SCENES[0]
    o.append(f'<g class="{m.window(t0 + 0.05, t1)}" opacity="0">')
    o.append(logo(360, 84, 80, cls=m.drop(0.2, t1)))
    o.append(text(400, 234, f"podbag {VERSION}", 60, C["ink"], 800, "middle", cls=m.rise(0.7, t1)))
    o.append(text(400, 272, L["tagline"], 20, C["muted"], None, "middle",
                  cls=m.rise(1.1, t1)))
    chips(m, o, 312, L["features"], 1.7, t1, step=0.25)
    o.append("</g>")


def scene_images(m, o, shots, L):
    (a0, a1), (b0, b1) = beats("images")
    o.append(f'<g class="{m.window(a0, a1)}" opacity="0">')
    caption(m, o, *L["captions"]["images"][0], a0, a1)
    shot(m, o, shots, L, "images", 40, 104, 720, a0 + 0.3, a1, (a0 + 2.2,))
    o.append("</g>")
    o.append(f'<g class="{m.window(b0, b1)}" opacity="0">')
    caption(m, o, *L["captions"]["images"][1], b0, b1)
    swap = b0 + 4.0
    o.append(f'<g class="{m.window(b0, swap + 0.3)}" opacity="0">')
    shot(m, o, shots, L, "layers", 40, 104, 720, b0, swap + 0.3, (b0 + 1.4, b0 + 2.4))
    o.append("</g>")
    o.append(f'<g class="{m.window(swap, b1)}" opacity="0">')
    shot(m, o, shots, L, "files", 40, 104, 720, swap - 0.3, b1, (swap + 0.9, swap + 1.8))
    o.append("</g></g>")


def scene_kubernetes(m, o, shots, L):
    (a0, a1), (b0, b1) = beats("kubernetes")
    o.append(f'<g class="{m.window(a0, a1)}" opacity="0">')
    caption(m, o, *L["captions"]["kubernetes"][0], a0, a1)
    h = shot(m, o, shots, L, "clusters", 40, 100, 720, a0, a1, (a0 + 2.0, a0 + 3.4))
    terminal(m, o, 40, 100 + h + 12, 720, TERMINAL["kube"], a0 + 4.2, a1, size=13.5)
    o.append("</g>")
    o.append(f'<g class="{m.window(b0, b1)}" opacity="0">')
    caption(m, o, *L["captions"]["kubernetes"][1], b0, b1)
    for i, row in enumerate(CRI_CHIPS):
        chips(m, o, 118 + i * 44, row, b0 + 0.8 + i * 0.45, b1, font=MONO, size=12.5)
    o.append(text(40, 246, L["experimental"], 12, C["again"], 700, cls=m.rise(b0 + 2.6, b1)))
    _, typed_at = terminal(m, o, 40, 258, 720, TERMINAL["kube-runtime"], b0 + 2.8, b1, size=14)
    o.append(text(400, 340, L["cri_note"], 15, C["muted"], None, "middle",
                  cls=m.rise(typed_at, b1)))
    o.append("</g>")


def scene_compose(m, o, L):
    (a0, a1), (b0, b1) = beats("compose")
    o.append(f'<g class="{m.window(a0, a1)}" opacity="0">')
    caption(m, o, *L["captions"]["compose"][0], a0, a1)
    # compose.yaml on the left, the terminal on the right.
    card = box(40, 108, 250, 186) + text(56, 132, "compose.yaml", 12, C["muted"], 700, font=MONO)
    for i, line in enumerate(COMPOSE_FILE):
        card += text(56, 160 + i * 22, line, 12.5, C["ink"], font=MONO, style="white-space:pre")
    o.append(f'<g class="{m.rise(a0 + 0.6, a1)}">{sample(card)}</g>')
    h, typed_at = terminal(m, o, 306, 108, 454, TERMINAL["compose"], a0 + 0.9, a1, size=13.5)
    out = box(306, 108 + h + 10, 454, 66, fill=TERM_BG)
    for i, line in enumerate(COMPOSE_OUT):
        mark, rest = line.split(" ", 1)
        ly = 108 + h + 34 + i * 24
        out += text(324, ly, mark, 12.5, C["once"], 700, font=MONO)
        out += text(344, ly, rest, 12.5, C["ink"], font=MONO, style="white-space:pre")
    o.append(f'<g class="{m.rise(typed_at - 0.9, a1)}">{sample(out)}</g>')
    # The path of a Compose command: the Docker CLI talks to Podbag's socket.
    left, right = L["compose_path"]
    lw, rw = em(left) * 15 + 40, em(right) * 15 + 40
    y, gap = 336, 170
    lx = 400 - (lw + gap + rw) / 2
    rx = lx + lw + gap
    o.append(f'<g class="{m.rise(a0 + 3.4, a1)}">' + box(lx, y, lw, 44, C["panel2"])
             + text(lx + lw / 2, y + 28, left, 15, C["ink"], 600, "middle") + "</g>")
    o.append(f'<g class="{m.rise(a0 + 3.7, a1)}">' + box(rx, y, rw, 44, C["panel2"], C["accent"])
             + text(rx + rw / 2, y + 28, right, 15, C["ink"], 700, "middle") + "</g>")
    o.append(stroke(m, lx + lw + 6, y + 22, rx - 6, y + 22, a0 + 3.9, a0 + 4.5, a1, C["line"], 2))
    o.append(flow(m, lx + lw + 6, y + 22, rx - 6, y + 22, a0 + 4.5, C["accent"], times=4, gap=0.6))
    o.append("</g>")

    o.append(f'<g class="{m.window(b0, b1)}" opacity="0">')
    caption(m, o, *L["captions"]["compose"][1], b0, b1)
    terminal(m, o, 40, 100, 720, TERMINAL["swarm"], b0 + 0.3, b1, size=13.5)
    swarm(m, o, L, b0, b1)
    o.append("</g>")


def node(x, y, w, h, role, engine, accent=False):
    return (box(x, y, w, h, C["panel2"] if accent else C["panel"],
                C["accent"] if accent else C["line"])
            + text(x + w / 2, y + 23, role, 15, C["ink"], 700, "middle")
            + text(x + w / 2, y + 42, engine, 12.5, C["muted"], None, "middle", font=MONO))


def swarm(m, o, L, b0, b1):
    """A manager and three workers; the middle worker is lost and its task moves on."""
    s = L["swarm"]
    mx, my, w, h = 315, 192, 170, 54
    o.append(f'<g class="{m.rise(b0 + 1.6, b1)}">' + node(mx, my, w, h, s["manager"], "podbag", True)
             + "</g>")
    workers = [(75, "podbag"), (315, "podbag"), (555, "Docker")]
    wy = 300
    lost_at = b0 + 4.4
    for i, (x, engine) in enumerate(workers):
        cx = x + w / 2
        o.append(stroke(m, 400, my + h, cx, wy, b0 + 2.0 + i * 0.15, b0 + 2.6 + i * 0.15, b1,
                        C["line"], 2))
        dim = ""
        if i == 1:
            dim = m.frames([(0, "opacity:1"), (lost_at, "opacity:1"), (lost_at + 0.4, "opacity:.35"),
                            (T, "opacity:.35")])
        o.append(f'<g class="{m.rise(b0 + 2.2 + i * 0.15, b1)}"><g class="{dim}">'
                 + node(x, wy, w, h, s["worker"], engine) + "</g></g>")
    # The lost worker's mark.
    o.append(f'<g class="{m.pop(lost_at, b1)}" style="{FILL_BOX_CENTRE}">'
             + box(400 - 44, wy - 14, 88, 24, C["bg"], C["again"], rx=12)
             + text(400, wy + 3, s["lost"], 12, C["again"], 700, "middle") + "</g>")
    o.append(ping(m, 400, wy + h / 2, 40, lost_at, C["again"]))
    # Tasks under their workers; web.2 moves from the lost worker to the Docker worker.
    ty = wy + h + 14

    def task(cx, name):
        return (box(cx - 30, ty, 60, 24, C["bg"], C["accent"], rx=6)
                + text(cx, ty + 16.5, name, 12, C["ink"], 600, "middle", font=MONO))

    o.append(f'<g class="{m.rise(b0 + 3.0, b1)}">' + sample(task(160, "web.1")) + "</g>")
    o.append(f'<g class="{m.rise(b0 + 3.2, b1)}">' + sample(task(675, "web.3")) + "</g>")
    moves = m.frames([(0, "transform:translate(0px,0px)"),
                      (lost_at + 0.5, "transform:translate(0px,0px);animation-timing-function:"
                                      "cubic-bezier(.45,0,.25,1)"),
                      (lost_at + 1.6, "transform:translate(205px,0px)"),
                      (T, "transform:translate(205px,0px)")])
    o.append(f'<g class="{m.rise(b0 + 3.1, b1)}"><g class="{moves}">' + sample(task(400, "web.2"))
             + "</g></g>")


# The terminal dashboard, drawn: where it sits and how big its letters are.
TUI = (40, 102, 720, 316)
TUI_SIZE = 11


def key_chips(m, keys, x, y, size=TUI_SIZE, gap=12, cls_for=None):
    """Keys and their labels in a row, as the dashboard draws them: (svg, x of each key)."""
    out, xs = "", []
    for k, label in keys:
        kw = em(k, MONO) * size
        lw = em(label, MONO) * size
        xs.append((x, kw + 6 + lw))
        cls = cls_for(k) if cls_for else None
        c = f' class="{cls}" style="{FILL_BOX_CENTRE}"' if cls else ""
        out += (f'<g{c}>' + box(x - 4, y - size - 2, kw + lw + 14, size + 8, C["panel2"],
                                C["panel2"], rx=3)
                + text(x, y, k, size, C["accent"], 700, font=MONO)
                + text(x + kw + 6, y, label, size, C["ink"], font=MONO) + "</g>")
        x += kw + 6 + lw + gap
    return out, xs


def tile_icon(kind, x, y, s, color):
    """The resource icons of the dashboard's tiles."""
    if kind == 1:
        return icon_layers(x, y, s, color)
    if kind == 2:
        return icon_disk(x, y, s, color)
    sw = max(2.0, s * 0.065)
    g = f'<g fill="none" stroke="{color}" stroke-width="{sw:.1f}" stroke-linejoin="round">'
    if kind == 0:  # a box
        cx = x + s / 2
        return (g + f'<path d="M{cx},{y + s * .1} L{x + s * .88},{y + s * .3} V{y + s * .72} '
                    f'L{cx},{y + s * .92} L{x + s * .12},{y + s * .72} V{y + s * .3} Z"/>'
                    f'<path d="M{x + s * .12},{y + s * .3} L{cx},{y + s * .5} L{x + s * .88},'
                    f'{y + s * .3} M{cx},{y + s * .5} V{y + s * .92}"/></g>')
    # a network: one box above, two below
    return (g + f'<rect x="{x + s * .36}" y="{y + s * .1}" width="{s * .28}" height="{s * .22}" rx="2"/>'
                f'<rect x="{x + s * .08}" y="{y + s * .68}" width="{s * .28}" height="{s * .22}" rx="2"/>'
                f'<rect x="{x + s * .64}" y="{y + s * .68}" width="{s * .28}" height="{s * .22}" rx="2"/>'
                f'<path d="M{x + s * .5},{y + s * .32} V{y + s * .5} M{x + s * .22},{y + s * .68} '
                f'V{y + s * .5} H{x + s * .78} V{y + s * .68}"/></g>')


def dashboard(m, o, L, t0, t1):
    """podbag tui over a whole scene: the Containers tile, then Images with its actions (first
    beat); R opens the run form, and the mouse opens Models, Extensions and Builders (second
    beat)."""
    ui = L["ui"]
    x, y, w, h = TUI
    s = TUI_SIZE
    mid = (t0 + t1) / 2
    pick = t0 + 2.4  # the selection moves from Containers to Images
    parts = [box(x, y, w, h, TERM_BG)]
    parts.append(f'<rect x="{x + 8}" y="{y + 8}" width="{w - 16}" height="20" rx="3" '
                 f'fill="{C["accent"]}" fill-opacity=".18"/>')
    head = f"podbag {VERSION}"
    parts.append(text(x + 16, y + 22, head, s, C["ink"], 700, font=MONO))
    hx = x + 16 + em(head, MONO) * s + 18
    parts.append(text(hx, y + 22, ui["engine"], s, C["muted"], font=MONO))
    parts.append(text(hx + em(ui["engine"], MONO) * s + 8, y + 22, "podbag", s, C["ink"], 700,
                      font=MONO))
    parts.append(text(x + w - 16, y + 22, "○ " + ui["polling"], s, C["muted"], None, "end",
                      font=MONO))
    # The four tiles.
    tw, th, ty = (w - 16 - 24) / 4, 62, y + 36
    counts = [5, 6, 3, 4]
    for i, (name, count) in enumerate(zip(ui["tiles"], counts)):
        tx = x + 8 + i * (tw + 8)
        parts.append(box(tx, ty, tw, th, C["panel"], C["line"], rx=4))
        parts.append(tile_icon(i, tx + 12, ty + 12, 38, C["accent"]))
        parts.append(text(tx + 62, ty + 27, str(count), 13, C["accent"], 700, font=MONO))
        parts.append(text(tx + 62, ty + 45, name, s, C["ink"], font=MONO, width=tw - 70))
        parts.append(text(tx + tw - 10, ty + th - 8, f"[{i + 1}]", 10, C["accent"], 700, "end",
                          font=MONO))
    step = "animation-timing-function:cubic-bezier(.2,.7,.2,1)"
    slide = m.frames([(0, "transform:translateX(0px)"), (pick, f"transform:translateX(0px);{step}"),
                      (pick + 0.35, f"transform:translateX({tw + 8:.1f}px)"),
                      (T, f"transform:translateX({tw + 8:.1f}px)")])
    parts.append(f'<rect class="{slide}" x="{x + 8}" y="{ty}" width="{tw:.1f}" height="{th}" rx="4" '
                 f'fill="{C["accent"]}" fill-opacity=".22" stroke="{C["accent"]}" '
                 f'stroke-dasharray="6 4" stroke-width="1.5"/>')
    # The actions of the selected tile.
    ay = ty + th + 21
    keys, _ = key_chips(m, ui["container_keys"], x + 16, ay)
    parts.append(f'<g class="{m.show(0.01, pick + 0.2, 0.2)}">{keys}</g>')
    run_at = mid + 0.9
    keys, _ = key_chips(m, ui["image_keys"], x + 16, ay,
                        cls_for=lambda k: m.pulse(run_at) if k == "R" else None)
    parts.append(f'<g class="{m.show(pick + 0.2, t1, 0.2)}">{keys}</g>')
    # The list and the details of the selection.
    py, ph = ay + 20, 128
    lw = 450
    parts.append(box(x + 8, py, lw, ph, TERM_BG, C["line"], rx=4))
    parts.append(box(x + 16 + lw, py, w - 24 - lw, ph, TERM_BG, C["line"], rx=4))
    cols = ui["cols"]
    containers = [("web", "nginx:alpine"), ("api", "python:3.12"), ("db", "postgres:16-alpine")]
    images = [("nginx:alpine, 1, stable", "52.4 MB"), ("postgres:16-alpine", "251 MB"),
              ("redis:7-alpine", "41.2 MB"), ("alpine:3.22", "3.9 MB")]

    def table(title, heads, rows, colours):
        out = text(x + 18, py + 4, title, s, C["accent"], 700, font=MONO,
                   style=f"paint-order:stroke;stroke:{TERM_BG};stroke-width:6px")
        cx = [x + 26, x + 250, x + 370]
        for c, head_ in zip(cx, heads):
            out += text(c, py + 26, head_, 10, C["muted"], 700, font=MONO)
        for r, row in enumerate(rows):
            ry = py + 48 + r * 20
            if r == 0:
                out += (f'<rect x="{x + 14}" y="{ry - 14}" width="{lw - 12}" height="19" rx="2" '
                        f'fill="{C["accent"]}" fill-opacity=".32"/>')
                out += text(x + 18, ry, "▸", s, C["ink"], 700, font=MONO)
            for c, value, colour in zip(cx, row, colours):
                out += text(c, ry, value, s, colour, 700 if r == 0 else None, font=MONO,
                            width=(cx[1] - cx[0] - 10) if c == cx[0] else None)
        return out

    def details(title, fields):
        dx = x + 28 + lw
        out = text(dx, py + 4, title, s, C["accent"], 700, font=MONO,
                   style=f"paint-order:stroke;stroke:{TERM_BG};stroke-width:6px")
        for r, (label, value) in enumerate(fields):
            out += text(dx, py + 26 + r * 34, label, 10, C["muted"], None, font=MONO)
            out += text(dx, py + 42 + r * 34, value, s, C["ink"], None, font=MONO,
                        width=w - 48 - lw)
        return out

    first = (table(ui["tiles"][0], [cols["name"], cols["image"], ui["status"]],
                   [(n, i, ui["running"]) for n, i in containers],
                   [C["ink"], C["ink"], C["once"]])
             + details("web", [(cols["image"], "nginx:alpine"), (ui["status"], ui["running"]),
                               (cols["ports"], "8080 → 80")]))
    second = (table(ui["tiles"][1], [cols["name"], cols["size"]], images, [C["ink"], C["ink"]])
              + details("nginx:alpine", [(cols["id"], "9d1f6a0c3e2b"), (ui["tags"], "alpine, 1, stable"),
                                         (cols["size"], "52.4 MB")]))
    parts.append(f'<g class="{m.show(0.01, pick + 0.2, 0.2)}">{first}</g>')
    parts.append(f'<g class="{m.show(pick + 0.2, t1, 0.2)}">{second}</g>')
    # Function keys; the mouse clicks Models, Extensions and Builders in the second beat.
    fy = py + ph + 25
    clicks = [mid + 4.4, mid + 5.4, mid + 6.4]
    fkeys, xs = key_chips(m, ui["fkeys"], x + 16, fy, size=10.5, gap=10)
    parts.append(fkeys)
    for (kx, kw), at in zip(xs[-3:], clicks):
        parts.append(f'<rect class="{m.pop(at, t1)}" x="{kx - 7:.1f}" y="{fy - 16:.1f}" '
                     f'width="{kw + 14:.1f}" height="23" rx="5" fill="none" stroke="{C["accent"]}" '
                     f'stroke-width="2" style="{FILL_BOX_CENTRE}"/>')
    o.append(f'<g class="{m.rise(t0 + 0.4, t1, dy=18)}">{sample("".join(parts))}')
    # The run form that R opens, over the list.
    run = ui["run"]
    fx, fyy, fw, fh = x + 120, y + 92, 480, 196
    form = [box(fx, fyy, fw, fh, C["panel"], C["accent"], rx=6),
            text(fx + 18, fyy + 28, run["title"], 14, C["ink"], 700)]
    for r, (label, value) in enumerate([(run["image"], "nginx:alpine"), (run["name"], "web"),
                                        (run["ports"], "8080 → 80"),
                                        (run["restart"], "unless-stopped")]):
        ry = fyy + 58 + r * 28
        form.append(text(fx + 18, ry, label, 12.5, C["muted"]))
        form.append(box(fx + 170, ry - 16, fw - 188, 22, TERM_BG, C["line"], rx=4))
        form.append(text(fx + 180, ry, value, 12, C["ink"], font=MONO))
    bw = em(run["button"]) * 13 + 32
    form.append(box(fx + fw - 18 - bw, fyy + fh - 40, bw, 28, C["accent"], C["accent"], rx=6))
    form.append(text(fx + fw - 18 - bw / 2, fyy + fh - 21, run["button"], 13, "#1b1320", 700,
                     "middle"))
    o.append(f'<g class="{m.windows((run_at + 0.5, mid + 3.9))}" opacity="0">'
             f'<g class="{m.pop(run_at + 0.5, mid + 3.9)}" style="{FILL_BOX_CENTRE}">'
             + sample("".join(form)) + "</g></g>")
    # The mouse pointer: in from the right, then onto each function key.
    stops = [(0, f"transform:translate({x + w + 40:.1f}px,{fy + 60:.1f}px)"),
             (clicks[0] - 0.9, f"transform:translate({x + w + 40:.1f}px,{fy + 60:.1f}px);{step}")]
    for (kx, kw), at in zip(xs[-3:], clicks):
        stops.append((at - 0.1, f"transform:translate({kx + kw / 2:.1f}px,{fy - 4:.1f}px);{step}"))
        stops.append((at + 0.3, f"transform:translate({kx + kw / 2:.1f}px,{fy - 4:.1f}px);{step}"))
    stops.append((T, stops[-1][1].split(";")[0]))
    pointer = m.frames(stops)
    o.append(f'<g class="{m.windows((clicks[0] - 1.0, t1))}" opacity="0"><g class="{pointer}">'
             f'<path d="M0 0v15l4-3.5 2.8 6 2.5-1.1-2.8-5.9H12z" fill="#fff" stroke="#111" '
             f'stroke-width=".9" stroke-linejoin="round"/></g></g>')
    o.append("</g>")


def scene_dashboard(m, o, L):
    (a0, a1), (b0, b1) = beats("dashboard")
    for (t0, t1), (title, line) in zip(((a0, a1), (b0, b1)), L["captions"]["dashboard"]):
        o.append(f'<g class="{m.window(t0, t1)}" opacity="0">')
        caption(m, o, title, line, t0, t1)
        o.append("</g>")
    o.append(f'<g class="{m.window(a0, b1)}" opacity="0">')
    dashboard(m, o, L, a0, b1)
    o.append("</g>")


def tray(m, o, L, x, y, t0, t1):
    """The tray menu of a sleeping VM: its state, Start VM and the terminal dashboard."""
    items = L["ui"]["tray"]
    w = max(em(s) for s in items) * 13.5 + 40
    rows = "".join(text(x + 18, y + 64 + i * 26, s, 13.5, C["ink"] if i else C["muted"],
                        600 if i == 1 else None) for i, s in enumerate(items))
    # A moon in the menu bar above the menu.
    o.append(f'<g class="{m.rise(t0, t1)}">'
             f'<rect x="{x}" y="{y}" width="{w:.1f}" height="28" rx="6" fill="{C["panel2"]}"/>'
             + icon_moon(x + 10, y + 3, 22, C["ink"])
             + box(x, y + 38, w, 18 + 26 * len(items), C["panel"], C["line"], rx=8)
             + rows + "</g>")


def scene_sleep(m, o, shots, L):
    (a0, a1), (b0, b1) = beats("sleep")
    o.append(f'<g class="{m.window(a0, a1)}" opacity="0">')
    caption(m, o, *L["captions"]["sleep"][0], a0, a1)
    h = shot(m, o, shots, L, "sleep-page", 40, 100, 720, a0, a1, (a0 + 4.6,))
    shot(m, o, shots, L, "sleep-card", 40, 100 + h + 14, 240, a0 + 1.4, a1, (a0 + 2.8,))
    tray(m, o, L, 312, 100 + h + 14, a0 + 3.4, a1)
    o.append("</g>")

    o.append(f'<g class="{m.window(b0, b1)}" opacity="0">')
    caption(m, o, *L["captions"]["sleep"][1], b0, b1)
    ui = L["ui"]
    ax, ay, aw, ah = 60, 200, 210, 104
    vx, vw = 530, 210
    o.append(f'<g class="{m.rise(b0 + 0.5, b1)}">' + box(ax, ay, aw, ah)
             + text(ax + aw / 2, ay + 44, L["app"][0], 19, C["ink"], 700, "middle")
             + text(ax + aw / 2, ay + 72, L["app"][1], 13.5, C["muted"], None, "middle") + "</g>")
    # The open connection, drawn as a dashed line with the socket's name on it.
    o.append(stroke(m, ax + aw, ay + ah / 2, vx, ay + ah / 2, b0 + 0.9, b0 + 1.6, b1, C["line"], 2))
    o.append(text(400, ay + ah / 2 - 12, "docker.sock", 13, C["muted"], None, "middle", font=MONO,
                  cls=m.rise(b0 + 1.4, b1)))
    sleep_at, req_at = b0 + 2.0, b0 + 4.2
    wake_at, answer_at = req_at + 0.8, req_at + 1.6
    o.append(f'<g class="{m.rise(b0 + 0.7, b1)}">' + box(vx, ay, vw, ah, C["panel2"], C["accent"])
             + text(vx + vw / 2, ay + 42, "Podbag VM", 19, C["ink"], 700, "middle") + "</g>")
    o.append(text(400, ay + ah / 2 + 26, L["connected"], 13, C["muted"], None, "middle",
                  cls=m.rise(sleep_at + 0.4, req_at, dy=6)))
    states = [(b0 + 0.7, sleep_at, ui["vm_running"], C["once"]),
              (sleep_at, wake_at, ui["vm_sleeping"], C["muted"]),
              (wake_at, b1, ui["vm_running"], C["once"])]
    for t0, t1, label, colour in states:
        dot = (f'<circle cx="{vx + vw / 2 - em(label) * 7.5 - 10:.1f}" cy="{ay + 68}" r="5" '
               f'fill="{colour}"/>')
        o.append(f'<g class="{m.windows((t0, t1))}" opacity="0">' + dot
                 + text(vx + vw / 2 + 4, ay + 73, label, 15, colour, 600, "middle") + "</g>")
    o.append(f'<g class="{m.windows((sleep_at, wake_at))}" opacity="0">'
             + icon_moon(vx + vw - 40, ay + 8, 30, C["accent"]) + "</g>")
    # A request goes over the connection, wakes the VM and its answer comes back.
    o.append(flow(m, ax + aw, ay + ah / 2, vx, ay + ah / 2, req_at, C["accent"], times=1,
                  took=0.8, r=6))
    o.append(text(400, ay + ah / 2 + 26, L["request"], 13, C["accent"], 600, "middle",
                  cls=m.rise(req_at, answer_at + 0.2, dy=6)))
    o.append(ping(m, vx + vw / 2, ay + ah / 2, 70, wake_at, C["accent"]))
    o.append(flow(m, vx, ay + ah / 2, ax + aw, ay + ah / 2, answer_at, C["once"], times=1,
                  took=0.8, r=6))
    o.append(text(400, ay + ah / 2 + 26, L["answer"], 13, C["once"], 600, "middle",
                  cls=m.rise(answer_at + 0.2, b1, dy=6)))
    o.append("</g>")


def scene_outro(m, o, L):
    _, t0, t1 = SCENES[-1]
    o.append(f'<g class="{m.window(t0, t1, ramp=0.5)}" opacity="0">')
    o.append(logo(368, 52, 64, cls=m.drop(t0 + 0.2, t1 + 1)))
    o.append(text(400, 168, f"podbag {VERSION}", 40, C["ink"], 800, "middle",
                  cls=m.rise(t0 + 0.5, t1 + 1)))
    x, y, w = 40, 196, 720
    o.append(f'<g class="{m.rise(t0 + 0.9, t1 + 1)}"><rect x="{x}" y="{y}" width="{w}" height="86" '
             f'rx="10" fill="{TERM_BG}" stroke="{C["line"]}"/>')
    for i, (line, note) in enumerate(zip(INSTALL, L["install"])):
        ty = y + 34 + i * 30
        o.append(text(x + 18, ty, line, 13, C["ink"], font=MONO))
        o.append(text(x + w - 18, ty, f"# {note}", 13, C["muted"], None, "end", font=MONO))
    o.append("</g>")
    o.append(text(400, 330, L["outro_note"], 17, C["muted"], None, "middle", cls=m.rise(t0 + 1.3, t1 + 1)))
    o.append("</g>")


def build(shots, lang):
    L = words(lang)
    m = Motion(T)
    o = []
    scene_intro(m, o, L)
    scene_images(m, o, shots, L)
    scene_kubernetes(m, o, shots, L)
    scene_compose(m, o, L)
    scene_dashboard(m, o, L)
    scene_sleep(m, o, shots, L)
    scene_outro(m, o, L)
    label = f"podbag {VERSION}: " + ", ".join(L["features"])
    return svg_doc(W, H, m, o, label, f"podbag {VERSION}", C["bg"], lang)


def stills(svg, out, fps=1.0):
    """Frames of the video at fps, without the MP4, to look at."""
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as d:
        page = Path(d) / "page.html"
        page.write_text('<!doctype html><html><meta charset="utf-8"><body style="margin:0;background:#000">'
                        + svg + "</body></html>")
        subprocess.run(["node", str(REPO / "dev/docs/frames.mjs"), page.as_uri(), str(out),
                        str(W), str(H), "1.6", str(fps), str(T)], check=True)
    print("wrote", out)


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--lang", choices=list(WORDS), default="en", help="language (en)")
    ap.add_argument("--shots", type=Path, help="use the pictures in this folder")
    ap.add_argument("--stills", type=Path, help="write one frame per second here")
    ap.add_argument("--video", action="store_true", help="write the MP4 to docs/media")
    a = ap.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        d = a.shots or Path(tmp)
        if not a.shots:
            take_snapshots(d, a.lang)
        svg = build(load_shots(d, a.lang), a.lang)
    print(f"svg: {len(svg) / 1e6:.1f} MB")
    if a.stills:
        stills(svg, a.stills)
    if a.video:
        render_video(svg, video_path(a.lang), W, H, T)


if __name__ == "__main__":
    main()
