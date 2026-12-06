"""
Generate the OpenSay mascot family illustrations and cut them to transparent PNG.

Usage:
    python3 generate_family.py            # all family assets
    python3 generate_family.py R1 R4      # only the listed jobs

Pipeline per job:
    1. agnes text-to-image (agnes-image-2.5-flash, 2K, 1:1) on a plain white canvas
    2. arm-count check via the matrix vision model -> regenerate until it matches
    3. matrix remove_image_background      -> transparent PNG
    4. resize to the slot size             -> frontend/public/mascots/

The arm-count gate exists because the image model happily draws a third arm when a
prompt mentions a shrug or a gesture on top of "both hands on the chin". Shipping a
three-armed character is an obvious visual defect, so a bad draw is thrown away and
regenerated instead of being written into the repo.

The API key is read from $AGNES_API_KEY or /tmp/.agnes_key; it never lives in the repo.
"""
import json
import os
import re
import subprocess
import sys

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

# 每张图最多重试几次：手气不好时多抽几张，别让一次失败毁掉一整轮。
MAX_ATTEMPTS = 3

# (tag, prompt file, output file, slot size, expected arm count)
# 鹦鹉噗噜没有手臂，只有翅膀，所以期望值是 0。
JOBS = [
    ("R1", "prompt_R1_kou_avatar.txt", "kou-avatar.png", 256, 2),
    ("R2", "prompt_R2_kou_listen.txt", "kou-listen.png", 1024, 2),
    ("R3", "prompt_R3_kou_cheer.txt", "kou-cheer.png", 1024, 2),
    ("R4", "prompt_R4_grey_avatar.txt", "grey-avatar.png", 256, 2),
    ("R5", "prompt_R5_grey_mark.txt", "grey-mark.png", 1024, 2),
    ("R6", "prompt_R6_ka_avatar.txt", "ka-avatar.png", 256, 2),
    ("R7", "prompt_R7_ka_blank.txt", "ka-blank.png", 1024, 2),
    ("R8", "prompt_R8_mum_avatar.txt", "mum-avatar.png", 256, 2),
    ("R9", "prompt_R9_dad_avatar.txt", "dad-avatar.png", 256, 2),
    ("R10", "prompt_R10_pulu_avatar.txt", "pulu-avatar.png", 256, 0),
    # 小译是机器人：两只短手臂，期望值仍是 2。
    ("R11", "prompt_R11_yi_avatar.txt", "yi-avatar.png", 256, 2),
]

STYLE = open(os.path.join(HERE, "family_style.txt"), encoding="utf-8").read().strip()
ONLY = {a.upper() for a in sys.argv[1:] if not a.startswith("-")}
JOBS = [j for j in JOBS if not ONLY or j[0] in ONLY]


def curl(args, data=None):
    p = subprocess.run(["curl", "-s", "-m", "300", *args], input=data, capture_output=True)
    return p.stdout


def mcode(*args):
    out = subprocess.run(["mcode-tools", *args], capture_output=True).stdout
    if not out:
        raise RuntimeError(f"mcode-tools {' '.join(args)} produced no output")
    return json.loads(out.decode())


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
    up = mcode("upload_temp_url", path)
    res = mcode(
        "connector", "call", "connector__matrix__remove_image_background",
        "--args", json.dumps({"image_url": up["temp_url"]}),
    )
    if res.get("code") != 0:
        raise RuntimeError(f"background removal failed: {res}")
    url = mcode("get_asset_url", res["node_id"])["download_url"]
    dest = path.replace(".png", "-cut.png")
    subprocess.run(["curl", "-s", "-m", "180", "-o", dest, url], check=False)
    return dest, res["node_id"]


def count_arms(path):
    """用视觉模型数一遍手臂。返回手臂数，识别不出来返回 -1。"""
    up = mcode("upload_temp_url", path)
    args = json.dumps(
        {
            "image_info": [
                {
                    "url": up["temp_url"],
                    "prompt": (
                        "Look at the character in this image and count how many arms it has. "
                        "A human or anthropomorphic character has arms; a bird has wings and "
                        "no arms. Count every arm you can see, including arms that are "
                        "partly hidden. Answer with one digit and nothing else."
                    ),
                }
            ]
        }
    )
    res = mcode(
        "connector", "call", "connector__matrix__describe_images", "--args", args
    )
    digits = re.findall(r"(?<!\d)([0-9])(?!\d)", json.dumps(res, ensure_ascii=False))
    for d in reversed(digits):
        return int(d)
    return -1


def main():
    os.makedirs(OUT, exist_ok=True)
    os.makedirs(TMP, exist_ok=True)

    ok = 0
    for tag, pf, name, size, arms in JOBS:
        try:
            body = open(os.path.join(HERE, pf), encoding="utf-8").read().strip()
            raw = os.path.join(TMP, name)
            good = None
            for attempt in range(1, MAX_ATTEMPTS + 1):
                url = generate(f"{STYLE}\n\n{body}")
                subprocess.run(["curl", "-s", "-m", "300", "-o", raw, url], check=False)
                if not os.path.exists(raw) or os.path.getsize(raw) < 5000:
                    print(f"[{tag}] attempt {attempt}: download failed", flush=True)
                    continue
                # 手臂数不对就是废稿：丢掉重抽，绝不写进仓库。
                found = count_arms(raw)
                if found == arms:
                    good = raw
                    break
                print(
                    f"[{tag}] attempt {attempt}: {found} arms, expected {arms} -> 丢弃重抽",
                    flush=True,
                )
            if good is None:
                print(f"[{tag}] FAILED: 没有抽到手臂数正确的稿子，保留原图不动", flush=True)
                continue

            cut, node = cutout(good)
            dest = os.path.join(OUT, name)
            subprocess.run(["sips", "-z", str(size), str(size), cut, "--out", dest],
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=False)
            if os.path.exists(dest) and os.path.getsize(dest) > 2000:
                print(f"[{tag}] OK {name} ({os.path.getsize(dest)} bytes, node {node})", flush=True)
                ok += 1
            else:
                print(f"[{tag}] cutout failed", flush=True)
        except Exception as e:  # noqa: BLE001 - one bad asset must not kill the batch
            print(f"[{tag}] ERROR {e}", flush=True)

    print(f"done: {ok}/{len(JOBS)}")
    return 0 if ok == len(JOBS) else 1


if __name__ == "__main__":
    sys.exit(main())
