"""Inspect frames from verify-video.ps1 -Scenario mouse (no desktop access)."""
import json
import math
import sys
from pathlib import Path

from PIL import Image

root = Path(sys.argv[1])
width, height = 500, 250
frame_bytes = width * height * 3
checks = {
    "left-drag-start": ((250, 140), lambda r, g, b: b > r + 15 and r > g + 10 and g < 207),
    "left-drag-end": ((300, 140), lambda r, g, b: b > r + 15 and r > g + 10 and g < 207),
    "right": ((350, 140), lambda r, g, b: r > g + 20 and g > b + 18 and b < 200),
    "middle": ((450, 140), lambda r, g, b: b > r + 22 and g > r + 14 and r < 180),
}
annuli = {
    "held": [(x, y) for x in range(-17, 18) for y in range(-17, 18) if 12 <= math.hypot(x, y) <= 16],
    "released": [(x, y) for x in range(-31, 32) for y in range(-31, 32) if 24 <= math.hypot(x, y) <= 30],
}
results = {}
for case in ("mp4-true", "gif-true", "gif-false"):
    best = {name: {phase: 0 for phase in annuli} for name in checks}
    frames = 0
    with (root / f"{case}.rgb").open("rb") as stream:
        while data := stream.read(frame_bytes):
            assert len(data) == frame_bytes, (case, "incomplete or incorrectly sized frame")
            frames += 1
            image = Image.frombytes("RGB", (width, height), data)
            for name, ((cx, cy), matches) in checks.items():
                for phase, offsets in annuli.items():
                    count = sum(matches(*image.getpixel((cx + x, cy + y))) for x, y in offsets)
                    if count > best[name][phase]:
                        best[name][phase] = count
                        if name != "left-drag-start" and case != "gif-false":
                            image.save(root / f"{case}-{name}-{phase}.png")
    assert frames >= 20, (case, "recording too short", frames)
    results[case] = {"frames": frames, "colored_pixels": best}

(root / "mouse-effects-results.json").write_text(json.dumps(results, indent=2), encoding="utf-8")
for case, result in results.items():
    for name, phases in result["colored_pixels"].items():
        for phase, count in phases.items():
            if name == "left-drag-start" and phase == "released":
                continue  # Release belongs at the end of the drag.
            if case == "gif-false":
                assert count == 0, (case, name, phase, "disabled effect left colored pixels", count)
            else:
                assert count >= 12, (case, name, phase, "missing colored halo", count)
print("MP4/GIF: button colors, held drag, expanding release and disabled highlighting: OK")
