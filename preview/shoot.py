"""Screenshot every screen of the real UI (mocked backend, fictional data).

    npx vite --config preview/vite.preview.config.ts      # other terminal
    python preview/shoot.py
"""
import os
from pathlib import Path

from playwright.sync_api import sync_playwright

OUT = Path(__file__).resolve().parent / "out"


def main():
    OUT.mkdir(exist_ok=True)
    with sync_playwright() as p:
        b = p.chromium.launch(channel="chrome", headless=True)
        for scheme in ("light", "dark"):
            page = b.new_page(viewport={"width": 1100, "height": 780}, color_scheme=scheme, device_scale_factor=1.5)
            page.goto("http://localhost:1450/", wait_until="domcontentloaded", timeout=90000)
            page.wait_for_selector("text=Make room", timeout=90000)
            page.fill(".goalrow input", "80")
            page.wait_for_timeout(300)
            page.screenshot(path=str(OUT / f"1-start-{scheme}.png"))
            page.click("text=Find the space")
            page.wait_for_selector(".card", timeout=30000)
            page.wait_for_timeout(500)
            page.screenshot(path=str(OUT / f"2-results-{scheme}.png"))
            page.click(".card:has-text('Old downloads you never edited') >> text=Show")
            page.wait_for_timeout(300)
            page.locator(".card:has-text('Old downloads you never edited')").scroll_into_view_if_needed()
            page.screenshot(path=str(OUT / f"3-items-{scheme}.png"))
            page.click("button.primary:has-text('Clean')")
            page.wait_for_selector(".modal")
            page.screenshot(path=str(OUT / f"4-confirm1-{scheme}.png"))
            page.click("text=Yes, continue")
            page.wait_for_selector("text=Move to Recycle Bin")
            page.screenshot(path=str(OUT / f"5-confirm2-{scheme}.png"))
            page.hover(".choice.destroy")
            page.wait_for_timeout(200)
            page.screenshot(path=str(OUT / f"5b-confirm2-hover-{scheme}.png"))
            page.click(".choice.destroy")
            page.wait_for_selector(".report", timeout=30000)
            page.wait_for_timeout(300)
            page.screenshot(path=str(OUT / f"6-report-{scheme}.png"))
            page.close()
    print("saved to", OUT, flush=True)
    os._exit(0)


if __name__ == "__main__":
    main()
