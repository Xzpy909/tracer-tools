"""Starts the inspector: python main.py [video]. With --serve it opens no window, for a browser or for tests."""

import sys
import time
from pathlib import Path

from inspector import log
from inspector.server import serve
from inspector.session import Session


def main():
    arguments = sys.argv[1:]
    log.begin()
    session = Session()
    session.initial = [str(Path(a).resolve()) for a in arguments if not a.startswith("--")]
    if "--serve" in arguments:
        server = serve(session, 8123)
        print(f"http://127.0.0.1:{server.server_port}", flush=True)
        try:
            while True:
                time.sleep(3600)
        except KeyboardInterrupt:
            session.do_stop()
            log.end()
        return
    from inspector.window import show
    show(session, serve(session))
    log.end()


if __name__ == "__main__":
    main()
