#!/usr/bin/env python3
"""Run in a test Sway session with swaybar, PyGObject and a linux-tray build.

desktop/linux/test-wayland-close.py target/debug/podbag-desktop
"""
import json
import os
import subprocess
import sys
import time

from gi.repository import Gio, GLib


def wait_for(check, description, app):
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        if app.poll() is not None:
            raise RuntimeError(f"Podbag exited while waiting for {description}")
        if result := check():
            return result
        time.sleep(0.1)
    raise TimeoutError(description)


def mapped(pid):
    nodes = [json.loads(subprocess.check_output(["swaymsg", "-rt", "get_tree"]))]
    while nodes:
        node = nodes.pop()
        if node.get("pid") == pid and node.get("app_id") == "podbag-desktop":
            return True
        nodes.extend(node["nodes"] + node["floating_nodes"])
    return False


bus = Gio.bus_get_sync(Gio.BusType.SESSION)


def call(dest, path, interface, method, signature, *args):
    return bus.call_sync(dest, path, interface, method, GLib.Variant(signature, args),
                         None, Gio.DBusCallFlags.NONE, 3000, None).unpack()


def tray_menu(pid):
    items, = call("org.kde.StatusNotifierWatcher", "/StatusNotifierWatcher",
                  "org.freedesktop.DBus.Properties", "Get", "(ss)",
                  "org.kde.StatusNotifierWatcher", "RegisteredStatusNotifierItems")
    for item in items:
        dest, _, path = item.partition("/")
        if path and call("org.freedesktop.DBus", "/org/freedesktop/DBus",
                         "org.freedesktop.DBus", "GetConnectionUnixProcessID", "(s)", dest) == (pid,):
            menu, = call(dest, "/" + path, "org.freedesktop.DBus.Properties", "Get",
                         "(ss)", "org.kde.StatusNotifierItem", "Menu")
            return dest, menu


def click(menu, label):
    interface = "com.canonical.dbusmenu"
    _, (_, _, items) = call(*menu, interface, "GetLayout", "(iias)", 0, 1, ["label"])
    item = next(i for i, props, _ in items if props.get("label") == label)
    call(*menu, interface, "Event", "(isvu)", item, "clicked", GLib.Variant("i", 0), 0)


def test_close(binary):
    with subprocess.Popen([binary, "--mock"], env=dict(os.environ, PODBAG_MOCK_LANG="en")) as app:
        try:
            wait_for(lambda: mapped(app.pid), "initial Wayland window", app)
            menu = wait_for(lambda: tray_menu(app.pid), "tray menu", app)
            for action in ("Open podbag", "Quit podbag"):
                # Sway sends xdg_toplevel.close to this test instance.
                subprocess.run(["swaymsg", f"[pid={app.pid}] kill"], check=True)
                wait_for(lambda: not mapped(app.pid), "window to disappear", app)
                click(menu, action)
                if action == "Open podbag":
                    wait_for(lambda: mapped(app.pid), "window to reopen", app)
            if app.wait(timeout=10) != 0:
                raise RuntimeError("Podbag failed to quit cleanly from the tray")
        finally:
            if app.poll() is None:
                app.kill()


if __name__ == "__main__":
    test_close(sys.argv[1])
