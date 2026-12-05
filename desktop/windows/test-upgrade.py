"""Exercise podbag upgrade on the disposable Windows runner used by test-installed.ps1."""
import argparse
from functools import partial
import hashlib
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
from threading import Thread
import time


def test_upgrade(cli, msi, arch, mode, installed_cli, old_version):
    target = subprocess.check_output([cli, "--version"], text=True).strip().split()[1]
    cli_asset = f"podbag-{arch}-windows.exe"
    msi_asset = f"podbag-desktop-{arch}-windows.msi"
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        downloads = []
        assets = {cli_asset: cli, msi_asset: msi}
        sums = []
        for name, path in assets.items():
            with path.open("rb") as data:
                sums.append(f"{hashlib.file_digest(data, 'sha256').hexdigest()}  {name}\n")
        assets["SHA256SUMS"] = root / "SHA256SUMS"
        assets["SHA256SUMS"].write_text("".join(sums), encoding="ascii")

        class Handler(SimpleHTTPRequestHandler):
            def do_GET(self):
                if self.path == "/repos/SteelCrab/podbag/releases/latest":
                    self.path = "/release.json"
                elif self.path.removeprefix("/") in assets:
                    downloads.append(self.path[1:])
                else:
                    self.send_error(404)
                    return
                super().do_GET()

            def translate_path(self, path):
                return str(assets.get(path[1:], root / "release.json"))

        with ThreadingHTTPServer(("127.0.0.1", 0), partial(Handler, directory=tmp)) as server:
            url = f"http://127.0.0.1:{server.server_port}"
            (root / "release.json").write_text(json.dumps({
                "tag_name": f"v{target}",
                "assets": [{"name": n, "browser_download_url": f"{url}/{n}"} for n in assets],
            }))
            Thread(target=server.serve_forever, daemon=True).start()
            try:
                # A separate CLI can be in a folder with the same name as the MSI directory.
                standalone = root / "Podbag Desktop" / "podbag.exe"
                standalone.parent.mkdir()
                shutil.copy2(cli, standalone)
                env = dict(os.environ, PODBAG_RELEASES_URL=url, PODBAG_UI_DIR=str(root / "ui"))
                env.pop("PODBAG_UPGRADE_CLI_ONLY", None)
                env.pop("PODBAG_UPGRADE_FROM", None)

                def check():
                    out = subprocess.check_output([standalone, "upgrade", "--check", "--json"], env=env)
                    return json.loads(out)

                assert check().get("desktop") == old_version
                assert not downloads
                exe = standalone
                if mode == "bundled":
                    # The old release predates this command. Bootstrap its CLI in place
                    # while leaving the previous MSI and Desktop registered and installed.
                    shutil.copy2(cli, installed_cli)
                    exe = installed_cli
                subprocess.run([exe, "upgrade", "--yes"], check=True, timeout=180,
                               env=dict(env, PODBAG_UPGRADE_FROM="0.0.1"))
                if mode == "bundled":
                    # The helper starts MSI after the bundled executable releases its lock.
                    deadline = time.monotonic() + 120
                    while check().get("desktop") != target:
                        if time.monotonic() >= deadline:
                            raise RuntimeError("The bundled CLI's MSI upgrade did not finish")
                        time.sleep(1)
                after = check()
                assert after["newer"] is False and after["current"] == target, after
                assert after.get("desktop") == (None if mode == "cli-only" else target), after
                assert downloads.count(cli_asset) == int(mode != "bundled"), downloads
                assert downloads.count(msi_asset) == int(mode != "cli-only"), downloads
                assert standalone.with_suffix(".exe.old").exists() == (mode != "bundled")
                previous = list(downloads)
                subprocess.run([exe, "upgrade", "--yes"], check=True, timeout=60, env=env)
                assert downloads == previous, downloads
            finally:
                server.shutdown()


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("cli", type=Path)
    p.add_argument("msi", type=Path)
    p.add_argument("arch", choices=["x86_64", "aarch64"])
    p.add_argument("mode", choices=["cli-only", "both", "bundled"])
    p.add_argument("--installed-cli", type=Path)
    p.add_argument("--old-version")
    a = p.parse_args()
    test_upgrade(a.cli.resolve(), a.msi.resolve(), a.arch, a.mode, a.installed_cli, a.old_version)
