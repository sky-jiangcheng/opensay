import json, subprocess, os, sys

BASE = "https://apihub.agnes-ai.com/v1"
# 密钥优先读环境变量 AGNES_API_KEY，其次读 /tmp/.agnes_key（两者都不存在时会报错退出）
KEY = os.environ.get("AGNES_API_KEY") or (
    open("/tmp/.agnes_key").read().strip() if os.path.exists("/tmp/.agnes_key") else ""
)
if not KEY:
    sys.exit("no API key: set AGNES_API_KEY or write the key to /tmp/.agnes_key")
PROMPT_DIR = os.path.dirname(os.path.abspath(__file__))   # brand/prompts/
OUT = os.path.dirname(PROMPT_DIR)                        # brand/
MODEL = "agnes-image-2.5-flash"

JOBS = [
    ("A", "prompt_A_icon.txt",   "opensay-brand-mark-3d",     "2K", "1:1"),
    ("B", "prompt_B_mascot.txt", "opensay-brand-mascot-3d",   "2K", "3:4"),
    ("C", "prompt_C_board.txt",  "opensay-brand-board-3d",    "2K", "16:9"),
    ("D", "prompt_D_appsource.txt", "opensay-appicon-source", "2K", "1:1"),
]

# 可选参数：只跑指定任务，例如 python3 generate.py D
ONLY = {a.upper() for a in sys.argv[1:] if not a.startswith("-")}


def post(payload):
    p = subprocess.run(
        ["curl", "-s", "-m", "300", "-X", "POST", f"{BASE}/images/generations",
         "-H", f"Authorization: Bearer {KEY}", "-H", "Content-Type: application/json",
         "--data-binary", "@-"],
        input=json.dumps(payload).encode(), capture_output=True)
    return p.stdout.decode()


def fetch(url, out):
    subprocess.run(["curl", "-s", "-m", "180", "-o", out, url], check=False)


ok = 0
for tag, pf, name, size, ratio in JOBS:
    if ONLY and tag not in ONLY:
        continue
    prompt = open(os.path.join(PROMPT_DIR, pf), encoding="utf-8").read().strip()
    payload = {"model": MODEL, "prompt": prompt, "size": size, "ratio": ratio, "n": 1}
    raw = post(payload)
    try:
        d = json.loads(raw)
    except Exception:
        print(f"[{name}] BAD JSON -> {raw[:300]}", flush=True)
        continue
    if "error" in d:
        print(f"[{name}] ERROR -> {json.dumps(d['error'], ensure_ascii=False)[:300]}", flush=True)
        continue
    url = d["data"][0]["url"]
    path = os.path.join(OUT, name + ".png")
    fetch(url, path)
    if os.path.exists(path) and os.path.getsize(path) > 5000:
        dims = subprocess.run(["sips", "-g", "pixelWidth", "-g", "pixelHeight", path],
                              capture_output=True).stdout.decode().replace("\n", " ")
        print(f"[{name}] OK {os.path.getsize(path)} bytes | {dims.strip()}", flush=True)
        ok += 1
    else:
        print(f"[{name}] DOWNLOAD FAILED", flush=True)

print(f"done: {ok}/{len(JOBS)}")
