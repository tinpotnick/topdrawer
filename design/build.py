#!/usr/bin/env python3
"""Fold index.html, mock.css, mock.js and the fonts into one file, looks.html.

A sandboxed browser (a Flatpak one, say) is handed only the file it was asked
to open, so the separate stylesheet, script and fonts never load.
"""
import base64, pathlib, re

here = pathlib.Path(__file__).parent
css = (here / "mock.css").read_text()
css = re.sub(r"url\((fonts/[^)]+)\)",
             lambda m: "url(data:font/woff2;base64,%s)" % base64.b64encode((here / m.group(1)).read_bytes()).decode(), css)
page = (here / "index.html").read_text()
page = page.replace('<link rel="stylesheet" href="mock.css">', "<style>\n%s</style>" % css)
page = page.replace('<script src="mock.js"></script>', "<script>\n%s</script>" % (here / "mock.js").read_text())
(here / "looks.html").write_text(page)
print("wrote", here / "looks.html", len(page) // 1024, "KB")
