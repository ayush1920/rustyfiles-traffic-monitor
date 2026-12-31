"""Exercise the plugin's real Xfce ABI on an isolated display with an isolated home."""
import ctypes as c
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import gi

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk, Gdk

assert os.environ.get("TM_TEST_DISPLAY") == os.environ["DISPLAY"]
root = Path(os.environ["XDG_CONFIG_HOME"]) / "traffic-monitor"
root.mkdir(parents=True, exist_ok=True)
snapshot = root / "sample.json"
def quota(g, claude):
    snapshot.write_text(json.dumps({"schema_version": 1, "accounts": [{
        "id": "example", "is_active": True, "label": "Demo",
        "quota_updated_at": int(time.time()), "g_5h": g, "g_wk": .68,
        "c_5h": claude, "c_wk": .63, "a_wk": .35,
        "g_5h_reset_at": int(time.time()) + 7200}]}))
quota(.82, .73)
(root / "config.toml").write_text(f"""
[general]
monitor_time_span_ms=500
[taskbar]
display_item_mask=3
[providers]
sources=[{{enabled=true,show_icon=true,snapshot='{snapshot}'}},{{}},{{}},{{}}]
options=[{{smart_mode=true,style=1}},{{}},{{}},{{}}]
""")
def monitor(*args):
    return subprocess.check_output(["traffic-monitor", *args], text=True, timeout=6)
def wait(duration):
    end = time.monotonic() + duration
    while time.monotonic() < end:
        while Gtk.events_pending():
            Gtk.main_iteration_do(False)
        time.sleep(.02)
def walk(w):
    yield w
    if isinstance(w, Gtk.Container):
        for v in w.get_children():
            yield from walk(v)
def labels():
    return [item.get_text() for item in walk(window) if isinstance(item, Gtk.Label)]
module = c.CDLL(sys.argv[1])
construct = module.xfce_panel_module_construct
ptr, s = c.c_void_p, c.c_char_p
construct.argtypes = [s, c.c_int, s, s, ptr, ptr]
construct.restype = ptr
screen = Gdk.Screen.get_default()
plugin = construct(b"trafficmonitor", 42, b"TrafficMonitor", b"Test", None, hash(screen))
assert plugin
window = Gtk.Window(title="Test Xfce host")
gtk = c.CDLL("libgtk-3.so.0")
gtk.gtk_container_add.argtypes = [ptr, ptr]
gtk.gtk_container_add(hash(window), plugin)
window.show_all()
try:
    wait(3.4)
    print("Panel", labels(), flush=True)
    assert any("82%" in l for l in labels())
    assert any(isinstance(w, Gtk.Image) for w in walk(window))
    quota(.82, .44)
    wait(3.4)
    print("Smart Mode", labels(), flush=True)
    assert any("44%" in l for l in labels()) and not any("82%" in l for l in labels())
    assert "44%" in monitor("--genmon")
    next(w for w in walk(window) if isinstance(w, Gtk.Button)).clicked()
    wait(1.2)
    def windows():
        return subprocess.check_output(["xwininfo","-root","-tree"],text=True)
    assert "TrafficMonitor settings" in windows(), windows()
    subprocess.run(["xdotool","search","--name","^TrafficMonitor settings$","windowfocus","--sync","%1","key","Escape"],check=True,timeout=5)
    wait(.8)
    assert "TrafficMonitor settings" not in windows(), windows()
    window.destroy()
    wait(6)
    print("Detached", [x.strip() for x in windows().splitlines() if "TrafficMonitor" in x], flush=True)
    assert '"TrafficMonitor"' in windows()
    assert json.loads(monitor("--snapshot"))["v"] == 1
finally:
    monitor("--quit")
    wait(.8)
print("PASS")
