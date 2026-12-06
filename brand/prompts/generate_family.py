"""
Generate the OpenSay mascot family illustrations and cut them to transparent PNG.

Usage:
    python3 generate_family.py            # all family assets
    python3 generate_family.py F1 F4      # only the listed jobs

Pipeline per job:
    1. agnes text-to-image (agnes-image-2.5-flash, 2K, 1:1) on a plain white canvas
    2. matrix remove_image_background      -> transparent PNG
    3. resize to the slot size             -> frontend/public/mascots/

The API key is read from $AGNES_API_KEY or /tmp/.agnes_key.
"""
import json, os, subprocess, sys

BASE = "https://apihub.agnes-ai.com/v1"
KEY = os.environ.get("AGNES_API_KEY") or (
    open("/tmp/.agnes_key").read().strip() if os.path.exists("/tmp/.agnes_key") else ""
)
if not KEY:
    sys.exit("no API key: set AGNES_API_KEY or write the key to /tmp/.agnes_key")

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.abspath(os.path.join(HERE, "../../frontend/public/mascots"))
TMP = "/tmp/opensay-family"
MODEL = "agnes-image-2.5-flash"

JOBS = [
    ("F1", "prompt_F1_kou_listen.txt",  "kou-listen.png",  1024),
    ("F2", "prompt_F2_kou_cheer.txt",   "kou-cheer.png",   1024),
    ("F3", "prompt_F3_grey_mark.txt",   "grey-mark.png",   1024),
    ("F4", "prompt_F4_ka_blank.txt",    "ka-blank.png",    1024),
    ("F5", "prompt_F5_pulu_speak.txt",  "pulu-speak.png",  1024),
    ("F6", "prompt_F6_kou_avatar.txt",  "kou-avatar.png",   256),
    ("F7", "prompt_F7_grey_avatar.txt", "grey-avatar.png",  256),
]

STYLE = open(os.path.join(HERE, "family_style.txt"), encoding="utf-8").read().strip()
ONLY = {a.upper() for a in sys.argv[1:] if not a.startswith("-")}


def curl(args, data=None):
    p = subprocess.run(["curl", "-s", "-m", "300", *args], input=data, capture_output=True)
    return p.stdout


def generate(prompt):
    payload = {"model": MODEL, "prompt": prompt, "size": "2K", "ratio": "1:1", "n": 1}
    raw = curl(
        ["-X", "POST", f"{BASE}/images/generations",
         "-H", f"Authorization: Bearer {KEY}", "-H", "Content-Type: application/json",
         "--data-binary", "@-"],
        data=json.dumps(payload).encode(),
    ).decode()
    try:
        d = json.loads(raw)
    except Exception:
        raise RuntimeError(f"bad json: {raw[:300]}")
    if "error" in d:
        raise RuntimeError(json.dumps(d["error"], ensure_ascii=False)[:300])
    return d["data"][0]["url"]


def cutout(path):
    """Run the matrix background remover and download the transparent result."""
    up = json.loads(subprocess.run(
        ["mcode-tools", "upload_temp_url", path], capture_output=True
    ).stdout.decode())
    res = json.loads(subprocess.run(
        ["mcode-tools", "connector", "call", "connector__matrix__remove_image_background",
         "--args", json.dumps({"image_url": up["temp_url"]})],
        capture_output=True,
    ).stdout.decode())
    if res.get("code") != 0:
        raise RuntimeError(f"background removal failed: {res}")
    url = json.loads(subprocess.run(
        ["mcode-tools", "get_asset_url", res["node_id"]], capture_output=True
    ).stdout.decode())["download_url"]
    dest = path.replace(".png", "-cut.png")
    subprocess.run(["curl", "-s", "-m", "180", "-o", dest, url], check=False)
    return dest, res["node_id"]


os.makedirs(OUT, exist_ok=True)
os.makedirs(TMP, exist_ok=True)

ok = 0
for tag, pf, name, size in JOBS:
    if ONLY and tag not in ONLY:
        continue
    try:
        body = open(os.path.join(HERE, pf), encoding="utf-8").read().strip()
        url = generate(f"{STYLE}\n\n{body}")
        raw = os.path.join(TMP, name)
        subprocess.run(["curl", "-s", "-m", "180", "-o", raw, url], check=False)
        if not os.path.exists(raw) or os.path.getsize(raw) < 5000:
            print(f"[{tag}] download failed", flush=True)
            continue
        cut, node = cutout(raw)
        dest = os.path.join(OUT, name)
        subprocess.run(["sips", "-z", str(size), str(size), cut, "--out", dest],
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=False)
        if os.path.exists(dest) and os.path.getsize(dest) > 2000:
            print(f"[{tag}] OK {name} ({os.path.getsize(dest)} bytes, node {node})", flush=True)
            ok += 1
        else:
            print(f"[{tag}] cutout failed", flush=True)
    except Exception as e:
        print(f"[{tag}] ERROR {e}", flush=True)

print(f"done: {ok}/{len(JOBS) if not ONLY else len(ONLY)}")
