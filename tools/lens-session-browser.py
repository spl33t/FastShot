"""Exercise the browser form in the Chrome process owned by the Windows gate."""
import argparse
import base64
import hashlib
import json
import re
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit, unquote

from playwright.sync_api import sync_playwright

parser = argparse.ArgumentParser()
parser.add_argument("--port", type=int, required=True)
parser.add_argument("--attempt", type=Path, required=True)
parser.add_argument("--local-only", action="store_true")
options = parser.parse_args()
root = options.attempt
url = (root / "bridge-url.txt").read_text(encoding="utf-8-sig").strip()
bridge = Path(unquote(urlsplit(url).path).lstrip("/"))
payload = json.loads(re.search(r'<script id="payload" type="application/json">(.*?)</script>', bridge.read_text(encoding="utf-8"), re.S).group(1))
png = base64.b64decode(payload["png"])
transport = {}


class Receiver(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        transport.update(method="POST", png_matches=png in body, bytes=len(body),
                         dimensions_match=f'{payload["width"]},{payload["height"]}'.encode() in body,
                         original_target_is_google=b"https://lens.google.com/v3/upload?" in body)
        self.send_response(303)
        self.send_header("Set-Cookie", "FastShotLens=browser-session; Path=/; HttpOnly; SameSite=Lax")
        self.send_header("Location", "/results")
        self.end_headers()

    def do_GET(self):
        transport["redirect_preserved_session"] = "FastShotLens=browser-session" in self.headers.get("Cookie", "")
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(("<!doctype html><title>FastShot Lens transport test</title>"
                         '<h1>FastShot: browser upload received</h1><img id="uploaded" src="data:image/png;base64,'
                         + base64.b64encode(png).decode() + '">').encode())


server = ThreadingHTTPServer(("127.0.0.1", 0), Receiver)
threading.Thread(target=server.serve_forever, daemon=True).start()
receiver = f"http://127.0.0.1:{server.server_port}"

try:
    with sync_playwright() as playwright:
        deadline = time.monotonic() + 12
        while True:
            try:
                browser = playwright.chromium.connect_over_cdp(f"http://127.0.0.1:{options.port}")
                break
            except Exception:
                if time.monotonic() >= deadline:
                    raise
                time.sleep(0.1)
        context = browser.contexts[0]
        page = context.pages[0]
        # Observe the product's real File/form code with a local receiver. This
        # test-only hook changes its destination after recording Google's URL;
        # Google's real endpoint below is used without this hook.
        page.add_init_script("""(() => {
          const submit = HTMLFormElement.prototype.submit;
          HTMLFormElement.prototype.submit = function () {
            if (location.search === '?fastshot-test=transport') {
              const target = document.createElement('input');
              target.type = 'hidden'; target.name = 'original_target'; target.value = this.action;
              this.appendChild(target); this.action = RECEIVER + '/upload';
            }
            return submit.call(this);
          };
        })();""".replace("RECEIVER", json.dumps(receiver)))
        page.goto(url + "?fastshot-test=transport", wait_until="domcontentloaded")
        page.wait_for_url(receiver + "/results")
        page.wait_for_function("document.querySelector('#uploaded')?.naturalWidth > 0")
        assert page.locator("#uploaded").evaluate("image => [image.naturalWidth,image.naturalHeight]") == [payload["width"], payload["height"]]
        page.screenshot(path=str(root / "browser-transport.png"))
        assert transport.get("png_matches") and transport.get("dimensions_match") and transport.get("original_target_is_google"), transport
        assert transport.get("redirect_preserved_session"), transport
        result = {"transport": transport, "png_sha256": hashlib.sha256(png).hexdigest()}

        if not options.local_only:
            try:
                page.goto(url, wait_until="domcontentloaded", timeout=30000)
            except Exception:
                if not page.url.startswith("https://"):
                    raise
            page.wait_for_url(re.compile(r"https://(?:www\.google\.com|lens\.google\.com)/.*"), timeout=30000)
            page.wait_for_load_state("domcontentloaded")
            page.wait_for_timeout(3500)
            body = page.locator("body").inner_text()
            labels = page.locator("[aria-label],[title],[data-tooltip]").evaluate_all("elements => elements.flatMap(e => ['aria-label','title','data-tooltip'].map(a => e.getAttribute(a) || ''))")
            images = page.locator("img").evaluate_all("elements => elements.map(e => ({src:e.currentSrc,alt:e.alt,width:e.naturalWidth,height:e.naturalHeight,top:e.getBoundingClientRect().top}))")
            page.screenshot(path=str(root / "google-results.png"))
            (root / "google-result.txt").write_text(body, encoding="utf-8")
            (root / "google-images.json").write_text(json.dumps(images, ensure_ascii=False, indent=2), encoding="utf-8")
            result["google_url"] = page.url
            if urlsplit(page.url).path.startswith("/sorry") or "подозрительный трафик" in body.lower() or "unusual traffic" in body.lower():
                result["google"] = "captcha_required"
                (root / "result.json").write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
                raise SystemExit(3)
            assert urlsplit(page.url).path == "/search", page.url
            invalid = [text for text in labels + [body] if "no longer valid" in text.lower() or "больше не действителен" in text.lower()]
            assert not invalid, invalid
            # A real loaded query thumbnail is required; colored text elsewhere
            # on a CAPTCHA/error page is not evidence of a successful search.
            thumbnails = [image for image in images if image["width"] >= 100 and image["height"] >= 50 and 0 <= image["top"] < 200]
            assert thumbnails, "Google did not display the uploaded-image thumbnail"
            result["google"] = "result_with_uploaded_image"

        (root / "result.json").write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
        print("Browser sent the exact PNG, preserved dimensions, and kept its session through POST/redirect")
finally:
    server.shutdown()
    server.server_close()
