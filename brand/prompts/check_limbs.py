#!/usr/bin/env python3
"""数手臂：用视觉模型检查角色图有没有多出第三条手臂。

用法：
    python3 check_limbs.py <image.png> [<image.png> ...]

对每张图输出 `<path>:<arm_count>`；arm_count 是 -1 表示视觉模型没给出可解析的答案。
"""
import json
import os
import re
import subprocess
import sys

PROMPT = (
    "Look at the character in this image and count how many arms it has. "
    "A human or anthropomorphic character has arms; a bird has wings and no arms. "
    "Count every arm you can see, including arms that are partly hidden. "
    "Answer with one digit and nothing else."
)


def mcode(*args):
    out = subprocess.run(["mcode-tools", *args], capture_output=True).stdout
    if not out:
        raise RuntimeError(f"mcode-tools {' '.join(args)} produced no output")
    return json.loads(out.decode())


def count_arms(path):
    """返回手臂数；识别不出来返回 -1。"""
    up = mcode("upload_temp_url", path)
    args = json.dumps(
        {"image_info": [{"url": up["temp_url"], "prompt": PROMPT}]}
    )
    res = mcode(
        "connector", "call", "connector__matrix__describe_images", "--args", args
    )
    text = json.dumps(res, ensure_ascii=False)
    digits = re.findall(r"(?<!\d)([0-9])(?!\d)", text)
    # 取最后一个独立数字：回答通常形如 "3" 或 "The character has 3 arms."
    for d in reversed(digits):
        return int(d)
    return -1


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        return 2
    bad = 0
    for path in sys.argv[1:]:
        if not os.path.exists(path):
            print(f"{path}:-1")
            bad += 1
            continue
        try:
            n = count_arms(path)
        except Exception as e:  # noqa: BLE001
            print(f"{path}:-1  ({e})")
            bad += 1
            continue
        print(f"{path}:{n}")
        if n < 0:
            bad += 1
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
