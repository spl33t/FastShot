"""Inspect media produced by the gated live recording controls scenario."""
import array
import json
import math
import sys
import wave
from pathlib import Path

from PIL import Image

root = Path(sys.argv[1])
previews = root / "notification-previews"
if previews.exists():
    for name in ("screenshot", "copied-saved", "video", "copied", "text"):
        card = Image.open(previews / f"{name}.png").convert("RGB")
        scale = card.width / 440
        region = card.crop(tuple(round(value * scale) for value in (16, 16, 56, 56)))
        purple = sum(r > 70 and g < 130 and b > 150 for r, g, b in region.getdata())
        assert purple > 200 * scale**2, (name, "brand icon is missing")
        headline = card.crop(tuple(round(value * scale) for value in (68, 36, 424, 58)))
        assert sum(max(pixel) < 150 for pixel in headline.getdata()) > 50 * scale**2, (name, "headline was not painted")
        assert abs(card.height - (124 if name in ("screenshot", "copied-saved", "video") else 96) * scale) < 2
before = Image.open(root / "before-pan.png").convert("RGB")
after = Image.open(root / "after-pan.png").convert("RGB")
assert before.size == after.size == (500, 250)
assert before.getpixel((50, 20))[1] > 140, "Initial crop lost the green fixture"
assert before.getpixel((50, 20))[0] < 80, "Initial fixture marker is not green"
assert min(after.getpixel((50, 20))) > 220, "The video did not follow the moved region"
red = lambda p: p[0] > 160 and p[1] < 130 and p[2] < 150
assert red(before.getpixel((300, 120))), "Initial annotation missing"
assert red(after.getpixel((200, 40))), "Annotations did not follow the new crop origin"
assert not red(after.getpixel((300, 120))), "Old annotation crop left stale pixels"

markers = json.loads((root / "audio-markers.json").read_text(encoding="utf-8-sig"))
with wave.open(str(root / "live-audio.wav")) as wav:
    assert wav.getnchannels() == 1 and wav.getsampwidth() == 2
    rate = wav.getframerate()
    samples = array.array("h", wav.readframes(wav.getnframes()))

results = {}
for name, at in markers.items():
    end = int((at - 0.1) * rate)
    segment = samples[end - int(0.3 * rate) : end]
    assert len(segment) == int(0.3 * rate), (name, at)
    rms = math.sqrt(sum(x * x for x in segment) / len(segment))
    amplitudes = {}
    for frequency in (440, 880):
        phase = 2 * math.pi * frequency / rate
        real = sum(x * math.cos(phase * i) for i, x in enumerate(segment))
        imag = sum(x * math.sin(phase * i) for i, x in enumerate(segment))
        amplitudes[frequency] = 2 * math.hypot(real, imag) / len(segment)
    results[name] = {"rms": rms, "amplitudes": amplitudes}

(root / "audio-measurements.json").write_text(json.dumps(results, indent=2), encoding="utf-8")
for name in ("silent_start", "system_off", "microphone_off"):
    assert results[name]["rms"] < 5, (name, results[name])
for name, frequency in (("system_on", 440), ("microphone_on", 880)):
    assert results[name]["amplitudes"][frequency] > 10, (name, results[name])
print("Moving crop, annotation alignment, initially silent audio and live source toggles: OK")
