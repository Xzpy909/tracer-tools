"""The window: WebView2 through pywebview, with dark window borders."""

import ctypes
import json
import os

import webview
from webview.dom import DOMEventHandler

from .tools import ROOT

VIDEOS = "Videos (*.mkv;*.mp4;*.mov;*.webm;*.avi;*.m2ts;*.ts;*.y4m;*.ivf;*.m4v;*.wmv;*.mpg)"


class Dialogs:
    def __init__(self, window):
        self.window = window

    def open(self):
        found = self.window.create_file_dialog(webview.FileDialog.OPEN, file_types=(VIDEOS, "All files (*.*)"))
        return list(found) if found else None

    def save(self, name):
        found = self.window.create_file_dialog(webview.FileDialog.SAVE, save_filename=name,
                                               file_types=("List of timestamps (*.csv)", "Encode with chapters (*.mkv)"))
        return found if isinstance(found, str) else found[0] if found else None


def show(session, server):
    window = webview.create_window("Video Encode Inspector", f"http://127.0.0.1:{server.server_port}/", width=1560, height=940,
                                   min_size=(1100, 680), background_color="#232326")
    session.dialogs = Dialogs(window)

    def dropped(event):
        paths = [f.get("pywebviewFullPath") for f in event["dataTransfer"]["files"]]
        paths = [p for p in paths if p]
        window.evaluate_js(f"Bridge.emit('files', {json.dumps(paths)})")

    def loaded():
        window.dom.document.events.dragover += DOMEventHandler(lambda _: None, True, True, debounce=500)
        window.dom.document.events.drop += DOMEventHandler(dropped, True, True)

    window.events.before_show += lambda: dark(window)
    window.events.loaded += loaded
    window.events.closed += session.do_stop
    webview.start(icon=str(ROOT / "icon.ico") if (ROOT / "icon.ico").is_file() else None,
                  private_mode=False, storage_path=str(ROOT / "work" / "webview"))


def dark(window):
    """Gives the title bar the colors of the page (Windows 11; Windows 10 makes it dark)."""
    if os.name != "nt":
        return
    try:
        handle = window.native.Handle.ToInt64()
        for attribute, value in ((20, 1), (35, 0x221F1F), (36, 0xE6E6E6)):      # dark mode, caption and text (BGR)
            number = ctypes.c_int(value)
            ctypes.windll.dwmapi.DwmSetWindowAttribute(ctypes.c_void_p(handle), attribute, ctypes.byref(number), 4)
    except (AttributeError, OSError):
        pass
