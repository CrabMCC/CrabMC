# /// script
# dependencies = ["python-xlib==0.33"]
# ///
"""Run with uv run tools/memory_cycles.py qt [--cycles 20] on Linux with Xvfb."""

import argparse
import csv
import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from Xlib import XK, X, display, error, protocol
from Xlib.ext import xtest

# English UI, default scale. Keep timing identical for each backend.
ROUTE = (
    ("Settings", "comma", [65, 108, 145, 20]),
    ("Edit Instance", "i", [65, 106, 225, 265, 24]),
    ("Add Instance", "n", [183, 220, 256, 292]),
)


LIFECYCLE = (
    ("Export Instance", "e", []),
    ("Copy Instance", "d", []),
    ("Change Group", "Shift_L+g", []),
    ("Settings", "Shift_L+a", []),
    ("Skin Manager", "Shift_L+s", []),
    ("Edit Instance", "i", [65, 106, 225, 265, 24]),
    ("Create Group", "Shift_L+n", []),
    ("Launch Offline", "Shift_L+o", []),
    ("Add Instance", "n", [146, 114]),
)
SCENARIOS = {
    "selection": (
        ("About", "F1", []),
        ("Settings", "comma", []),
        ("Edit Instance", "i", []),
        ("Copy Instance", "d", []),
    ),
    "catalogs": ROUTE,
    "lifecycle": LIFECYCLE,
    "recreate-settings": (("Settings", "comma", []),),
}
DESTRUCTION_EVENTS = {
    "selection": ("about", "copy"),
    "catalogs": ("add_instance",),
    "lifecycle": ("export", "copy", "skin_manager", "add_instance"),
    "recreate-settings": ("settings",),
}


def fixture(root, scenario):
    uid = "c52c1b36-203c-4671-88d9-4cd18ad604ec"
    config = {
        "setup": {"completed": True},
        "language": "en",
        "last_selected_instance": uid,
        "appearance": {"theme_id": "warm-paper"},
        "general": {
            "automatically_check_for_updates": False,
            "download_game_files_on_creation": False,
        },
    }
    if scenario == "selection":
        config["last_selected_instance"] = None
    if scenario == "lifecycle":
        config["minecraft"] = {"tweaks": {"local_skins": True}}
        account = {
            "id": "offline-test",
            "uuid": "51af1137ba9f43f1a9b090a664290666",
            "username": "Test",
            "kind": "offline",
            "is_default": True,
        }
        (root / "accounts.json").write_text(json.dumps({"accounts": [account]}))
    (root / "config.json").write_text(json.dumps(config))
    folder = root / "instances" / "benchmark"
    folder.mkdir(parents=True)
    instance = {
        "id": uid,
        "name": "Memory Benchmark",
        "minecraft_version": "1.21.1",
        "version_type": "release",
        "created_at": "2026-01-01T00:00:00Z",
        "updated_at": "2026-01-01T00:00:00Z",
    }
    if scenario == "selection":
        for i in range(3):
            row = dict(instance, name=f"Bench {i}", id=uid[:-1] + str(i))
            target = folder if not i else folder.parent / f"test{i}"
            target.mkdir(exist_ok=True)
            (target / "instance.json").write_text(json.dumps(row))
    else:
        (folder / "instance.json").write_text(json.dumps(instance))


def exercise(app, cycles, scenario, path):
    d = display.Display()
    root = d.screen().root
    name = d.intern_atom("_NET_WM_NAME")
    output = csv.writer(sys.stdout)
    output.writerow(
        [
            "cycle",
            "view",
            "phase",
            "map_ms",
            "rss_kib",
            "pss_kib",
            "private_kib",
            "anonymous_kib",
            "native_exists",
            "vmrss_kib",
            "rssanon_kib",
            "private_dirty_kib",
        ]
    )

    def sample(i, title, phase, window=None, latency=None):
        values = {}
        for line in Path(f"/proc/{app.pid}/smaps_rollup").read_text().splitlines():
            if ":" in line:
                key, value = line.split(":", 1)
                values[key] = int(value.split()[0])
        for line in Path(f"/proc/{app.pid}/status").read_text().splitlines():
            if line.startswith(("VmRSS:", "RssAnon:")):
                values[line.split(":")[0]] = int(line.split()[1])
        output.writerow(
            [
                i,
                title,
                phase,
                latency,
                values["Rss"],
                values["Pss"],
                values["Private_Clean"] + values["Private_Dirty"],
                values["Anonymous"],
                window in root.query_tree().children,
                values["VmRSS"],
                values["RssAnon"],
                values["Private_Dirty"],
            ]
        )
        sys.stdout.flush()

    def wait(title, visible=True):
        deadline = time.monotonic() + 15
        while app.poll() is None and time.monotonic() < deadline:
            for w in root.query_tree().children:
                try:
                    if w.get_attributes().map_state != X.IsViewable:
                        continue
                    prop = w.get_full_property(name, X.AnyPropertyType)
                    if prop and title.encode() in prop.value:
                        if visible:
                            return w
                        break
                except error.BadWindow:
                    continue
            else:
                if not visible:
                    return
            time.sleep(0.007)
        raise RuntimeError(
            f"{title} did not reach visible={visible}, exit={app.poll()}"
        )

    def close(w):
        event = protocol.event.ClientMessage(
            window=w,
            client_type=d.intern_atom("WM_PROTOCOLS"),
            data=(32, [d.intern_atom("WM_DELETE_WINDOW"), 0, 0, 0, 0]),
        )
        w.send_event(event)
        d.sync()

    def press(*names):
        main.set_input_focus(X.RevertToPointerRoot, X.CurrentTime)
        keys = [d.keysym_to_keycode(XK.string_to_keysym(s)) for s in names]
        for code in keys:
            xtest.fake_input(d, X.KeyPress, code)
        for code in reversed(keys):
            xtest.fake_input(d, X.KeyRelease, code)
        d.sync()

    def click_card(x):
        pos = main.get_geometry()
        xtest.fake_input(d, X.MotionNotify, x=pos.x + x, y=pos.y + 92)
        xtest.fake_input(d, X.ButtonPress, 1)
        xtest.fake_input(d, X.ButtonRelease, 1)
        d.sync()

    def window_icon(window):
        prop = window.get_full_property(d.intern_atom("_NET_WM_ICON"), X.AnyPropertyType)
        return prop.value if prop else None

    def check_selection(previous):
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            current = json.loads((path / "config.json").read_text()).get("last_selected_instance")
            if current and current != previous:
                return current
            time.sleep(0.05)
        raise RuntimeError("Selection did not change")

    main = wait("CrabMC")
    sample(0, "main", "startup", main)
    time.sleep(2.6)
    sample(0, "main", "initial", main)
    if scenario == "selection":
        click_card(157)
        selected = check_selection(None)
        sample(0, "main", "first_selection", main)
        original = selected
        seen = {selected}
        for i in range(60):
            click_card((62, 300, 157)[i % 3])
            if i < 3:
                selected = check_selection(selected)
                seen.add(selected)
            else:
                time.sleep(0.07)
        if len(seen) != 3 or original != selected:
            raise RuntimeError("Expected three distinct cards in the first round")
        time.sleep(0.4)
        sample(0, "main", "switch60", main)
        press("Left")
        adjacent = check_selection(selected)
        press("Right")
        if check_selection(adjacent) != selected:
            raise RuntimeError("Keyboard navigation did not return to the original card")
        if "secondary_windows_created_on_demand" in (path / "startup.log").read_text():
            raise RuntimeError("Selecting an instance initialized secondary windows")

    for i in range(1, cycles + 1):
        for title, shortcut, rows in SCENARIOS[scenario]:
            start = time.monotonic()
            press(*(["F1"] if shortcut == "F1" else ["Control_L", *shortcut.split("+")]))
            child = wait(title)
            latency = round(1000 * (time.monotonic() - start))
            time.sleep(0.4 if shortcut == "e" else 0.2)
            for y in rows:
                pos = child.get_geometry()
                xtest.fake_input(d, X.MotionNotify, x=pos.x + 62, y=pos.y + y)
                xtest.fake_input(d, X.ButtonPress, 1)
                xtest.fake_input(d, X.ButtonRelease, 1)
                d.sync()
                time.sleep(0.85 if shortcut == "n" else 0.16)
            if scenario == "selection":
                logo = window_icon(main)
                if logo is None or window_icon(child) != logo:
                    raise RuntimeError(f"Missing or changed launcher icon on {title}")
            sample(i, title, "open", child, latency)
            close(child)
            wait(title, False)
            time.sleep(0.5)
            sample(i, title, "closed", child)
        time.sleep(1)
        sample(i, "main", "idle", main)
    time.sleep(15)
    sample(cycles, "main", "settled", main)
    close(main)
    if app.wait(timeout=10):
        raise RuntimeError(f"CrabMC exited with {app.returncode}")


def run():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("backend", choices=["qt", "winit-software"])
    parser.add_argument("--scenario", choices=SCENARIOS, default="catalogs")
    parser.add_argument("--cycles", type=int, default=20)
    parser.add_argument("--binary", default="target/fast-release/crabmc")
    args = parser.parse_args()
    # Always isolate synthetic keyboard and pointer input from the user's desktop.
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder)
        fixture(path, args.scenario)
        with subprocess.Popen(
            [
                "Xvfb",
                "-displayfd",
                "1",
                "-screen",
                "0",
                "1400x950x24",
                "-nolisten",
                "tcp",
            ],
            stdout=subprocess.PIPE,
        ) as x:
            try:
                os.environ["DISPLAY"] = f":{int(x.stdout.readline())}"
                os.environ.pop("WAYLAND_DISPLAY", None)
                os.environ.pop("WAYLAND_SOCKET", None)
                env = dict(
                    os.environ,
                    CRAB_PORTABLE_DIR=folder,
                    QT_QPA_PLATFORM="xcb",
                    XDG_SESSION_TYPE="x11",
                    CRAB_STARTUP_LOG=str(path / "startup.log"),
                )
                if args.scenario == "recreate-settings":
                    env["CRAB_SECONDARY_EVICT_DELAY_MS"] = "0"
                else:
                    env.pop("CRAB_SECONDARY_EVICT_DELAY_MS", None)
                with subprocess.Popen(
                    [args.binary, "--backend", args.backend], env=env, stdout=sys.stderr
                ) as app:
                    try:
                        exercise(app, args.cycles, args.scenario, path)
                    finally:
                        if app.poll() is None:
                            app.kill()
                log = (path / "startup.log").read_text()
                for component in DESTRUCTION_EVENTS[args.scenario]:
                    count = log.count(f"{component}_component_destroyed")
                    print(f"{component} destruction events: {count}", file=sys.stderr)
                    if count != args.cycles:
                        raise RuntimeError(
                            f"Expected {args.cycles} destructions for {component}, got {count}"
                        )
            finally:
                x.terminate()


if __name__ == "__main__":
    run()
