"""Draws the charts of this report and prints its tables from the CSV files.

Run with Python 3.9 or later: python3 build.py
"""
import csv
import json
from collections import Counter
from decimal import Decimal, ROUND_HALF_UP
from html import escape
from pathlib import Path
from statistics import median

HERE = Path(__file__).resolve().parent
WIDTH, LEFT, RIGHT = 480, 172, 56
FONT = "system-ui, -apple-system, 'Segoe UI', 'PingFang TC', 'Microsoft JhengHei', 'Noto Sans TC', sans-serif"
THEMES = {
    "light": {"surface": "#ffffff", "ink": "#1f2328", "muted": "#59636e", "grid": "#e4e7eb", "bar": "#b6d5f8", "dot": "#1b64be"},
    "dark": {"surface": "#0d1117", "ink": "#f0f6fc", "muted": "#9198a1", "grid": "#2a313c", "bar": "#173f73", "dot": "#519ced"},
}
TEXT = {
    "en": {
        "casterwall-builtin": "CasterWall", "casterwall-builtin-long": "CasterWall, built-in", "casterwall-official": "CasterWall, official",
        "multitwitch-chrome": "MultiTwitch, Chrome", "multitwitch-webkit": "MultiTwitch, WebKit",
        "viewgrid-chrome": "ViewGrid, Chrome", "viewgrid-webkit": "ViewGrid, WebKit",
        "nochat": "Without chat", "chat": "With chat", "cpu": "CPU, % of one core", "memory": "Memory, MB",
        "pixels": "CPU time per million decoded pixels, ms", "decoded": "Decoded picture, million pixels per second",
        "median": "Bar and number: median. Dots: single runs.", "few": "Dashed outline: only one or two runs.", "none": "no accepted run", "run": "1 run", "runs": "{} runs",
        "statuses": ["Accepted", "Rejected", "Superseded"], "setup": "Setup", "round": "Round", "categories": "Game categories (streams)", "Other categories": "Other categories",
        "viewers": "Viewers in total", "messages": "Chat messages per minute in total", "to": " to ", "comma": ", ", "between": ", ",
        "columns": ["Runs", "CPU, % of one core", "CPU, 95th percentile", "Memory, MB", "Million pixels per second", "CPU ms per million pixels", "Received, Mbit/s", "Buffered in stream 1, s", "Buffered in the others, s"],
    },
    "zh-TW": {
        "casterwall-builtin": "CasterWall", "casterwall-builtin-long": "CasterWall (內建)", "casterwall-official": "CasterWall (官方)",
        "multitwitch-chrome": "MultiTwitch (Chrome)", "multitwitch-webkit": "MultiTwitch (WebKit)",
        "viewgrid-chrome": "ViewGrid (Chrome)", "viewgrid-webkit": "ViewGrid (WebKit)",
        "nochat": "不開聊天室", "chat": "開聊天室", "cpu": "CPU 用量（單一核心的 %）", "memory": "記憶體用量（MB）",
        "pixels": "每解碼一百萬像素的 CPU 時間（毫秒）", "decoded": "每秒解碼的畫面（百萬像素）",
        "median": "長條與數字是中位數，圓點是每一次測試。", "few": "虛線框：只有一次或兩次測試。", "none": "沒有採用的測試", "run": "1 次", "runs": "{} 次",
        "statuses": ["採用", "未採用", "已被取代"], "setup": "組合", "round": "輪次", "categories": "遊戲分類（直播數）", "Other categories": "其他分類",
        "viewers": "總觀看人數", "messages": "每分鐘聊天訊息總數", "to": "～", "comma": "、", "between": "，",
        "columns": ["次數", "CPU（單一核心的 %）", "CPU 第 95 百分位", "記憶體（MB）", "每秒百萬像素", "每百萬像素的 CPU 毫秒", "下載流量（Mbit/s）", "第 1 個直播的緩衝秒數", "其他直播的緩衝秒數"],
    },
}
METRICS = [("cpu_percent", 1), ("cpu_p95_percent", 1), ("memory_mb", 0), ("decoded_megapixels_per_second", 1), ("cpu_ms_per_megapixel", 2),
           ("received_mbps", 1), ("buffered_first_s", 1), ("buffered_others_s", 1)]
SETUPS = ["casterwall-builtin", "multitwitch-chrome", "casterwall-official", "multitwitch-webkit", "viewgrid-webkit", "viewgrid-chrome"]


def load(session, name):
    with open(HERE / "data" / session / f"{name}.csv", newline="", encoding="utf-8") as file:
        return list(csv.DictReader(file))


RUNS = {session: load(session, "runs") for session in ("main", "supplement")}


def values(session, setup, metric):
    return [Decimal(run[metric]) for run in RUNS[session] if run["setup"] == setup and run["status"] == "accepted"]


def number(value, digits):
    return f"{value.quantize(Decimal(1).scaleb(-digits), ROUND_HALF_UP):,}"


def draw(name, language, theme, panels, notes, counts=False):
    """With counts, every row names its number of runs and bars of fewer than three runs are only outlined."""
    words, colours = TEXT[language], THEMES[theme]
    parts, y = [], 8

    def text(x, y, value, size=15, colour="ink", anchor="start", weight=400):
        parts.append(f'<text x="{x:.1f}" y="{y:.1f}" font-size="{size}" fill="{colours[colour]}" text-anchor="{anchor}" font-weight="{weight}">{escape(value)}</text>')

    plot = WIDTH - LEFT - RIGHT
    for title, top, step, digits, groups in panels:
        text(8, y + 18, title, 16, weight=600)
        y += 30
        start, body = y, len(parts)
        for group, rows in groups:
            if group:
                text(8, y + 16, group, 14, "muted")
                y += 24
            for label, found in rows:
                middle = y + (19 if counts else 15)
                text(16, middle + (-2 if counts else 5), label)
                if counts:
                    text(16, middle + 14, words["run"] if len(found) == 1 else words["runs"].format(len(found)), 13, "muted")
                if found:
                    centre = median(found)
                    end = LEFT + plot * float(centre) / top
                    style = f'fill="none" stroke="{colours["dot"]}" stroke-width="1.5" stroke-dasharray="4 3"' if counts and len(found) < 3 else f'fill="{colours["bar"]}"'
                    parts.append(f'<path d="M{LEFT} {middle - 10}H{end - 4:.1f}a4 4 0 0 1 4 4v12a4 4 0 0 1 -4 4H{LEFT}z" {style}/>')
                    for i, value in enumerate(found):
                        shift = (i - (len(found) - 1) / 2) * 7
                        parts.append(f'<circle cx="{LEFT + plot * float(value) / top:.1f}" cy="{middle + shift:.1f}" r="4" fill="{colours["dot"]}" stroke="{colours["surface"]}" stroke-width="1.5"/>')
                    text(WIDTH - 8, middle + 5, number(centre, digits), anchor="end", weight=600)
                else:
                    text(LEFT + 8, middle + 5, words["none"], 14, "muted")
                y += 42 if counts else 32
        lines = []
        for tick in range(int(top / step) + 1):
            x = LEFT + plot * tick * step / top
            lines.append(f'<path d="M{x:.1f} {start}V{y}" stroke="{colours["grid"]}"/>')
            text(x, y + 17, f"{tick * step:,}" if isinstance(step, int) else f"{tick * step:.1f}", 13, "muted", "middle")
        parts[body:body] = lines
        y += 34
    for note in notes:
        text(8, y + 12, note, 13, "muted")
        y += 18
    y += 6
    svg = (f'<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{y}" viewBox="0 0 {WIDTH} {y}" font-family="{FONT}">'
           f'<rect width="{WIDTH}" height="{y}" fill="{colours["surface"]}"/>' + "\n".join(parts) + "</svg>\n")
    (HERE / "charts" / f"{name}.{language}.{theme}.svg").write_text(svg, encoding="utf-8")


def compared(session, setups, language):
    words = TEXT[language]

    def groups(metric):
        return [(words[chat], [(words[setup], values(session, f"{setup}-{chat}", metric)) for setup in setups]) for chat in ("nochat", "chat")]

    return [(words["cpu"], 80, 20, 1, groups("cpu_percent")), (words["memory"], 2000, 500, 0, groups("memory_mb"))]


def charts():
    engine = ["casterwall-builtin", "casterwall-official", "multitwitch-webkit", "viewgrid-webkit"]
    for language, words in TEXT.items():
        def rows(metric):
            return [("", [(words.get(setup + "-long", words[setup]), values("main", setup + "-nochat", metric)) for setup in engine])]

        same = [(words["decoded"], 250, 50, 1, rows("decoded_megapixels_per_second")), (words["pixels"], 2, 0.5, 2, rows("cpu_ms_per_megapixel"))]
        for theme in THEMES:
            draw("main", language, theme, compared("main", ["casterwall-builtin", "multitwitch-chrome"], language), [words["median"]])
            draw("same-engine", language, theme, same, [words["median"]])
            draw("viewgrid", language, theme, compared("supplement", ["casterwall-builtin", "multitwitch-chrome", "viewgrid-chrome", "viewgrid-webkit"], language), [words["median"], words["few"]], counts=True)


def table(head, rows):
    return "\n".join("| " + " | ".join(map(str, row)) + " |" for row in [head, ["---"] * len(head), *rows]) + "\n"


def spread(found, digits, language):
    if not found:
        return "—"
    if len(found) == 1:
        return number(found[0], digits)
    return f"{number(median(found), digits)} ({number(min(found), digits)}{TEXT[language]['to']}{number(max(found), digits)})"


def results(session, setups, chat, language):
    """One row per figure and one column per setup, so that the table stays narrow."""
    words = TEXT[language]
    rows = [[words["columns"][0], *(len(values(session, f"{setup}-{chat}", "cpu_percent")) for setup in setups)]]
    for title, (metric, digits) in zip(words["columns"][1:], METRICS):
        rows.append([title, *(spread(values(session, f"{setup}-{chat}", metric), digits, language) for setup in setups)])
    return table([words[chat], *(words.get(setup + "-long", words[setup]) for setup in setups)], rows)


def counted(session, language):
    words = TEXT[language]
    states = ["accepted", "rejected", "superseded"]
    found = Counter((run["setup"], run["status"]) for run in RUNS[session])
    rows = [[f"{words.get(setup + '-long', words[setup])}{words['between']}{words[chat].lower()}", *(found[f"{setup}-{chat}", state] for state in states)]
            for setup in SETUPS for chat in ("nochat", "chat") if any(run["setup"] == f"{setup}-{chat}" for run in RUNS[session])]
    return table([words["setup"], *words["statuses"]], rows)


def conditions(session, language):
    words, rows = TEXT[language], []
    metadata = json.loads((HERE / "data" / "metadata.json").read_text(encoding="utf-8"))
    categories = {str(item["repeat"]): item["categoriesStart"] for item in metadata["sessions"][session]["rounds"]}
    for repeat in "123":
        runs = [run for run in RUNS[session] if run["round"] == repeat and run["status"] == "accepted"]
        if runs:
            span = [f"{number(min(found), 0)}{words['to']}{number(max(found), 0)}" for found in
                    ([Decimal(run[metric]) for run in runs] for metric in ("viewers", "chat_messages_per_minute"))]
            rows.append([repeat, words["comma"].join(f"{words.get(item['category'], item['category'])} ({item['streams']})" for item in categories[repeat]), *span])
    return table([words["round"], words["categories"], words["viewers"], words["messages"]], rows)


def tables():
    main, engine = ["casterwall-builtin", "multitwitch-chrome"], ["casterwall-builtin", "casterwall-official", "multitwitch-webkit", "viewgrid-webkit"]
    for language in TEXT:
        print(f"# {language}\n")
        for part in (
            results("main", main, "nochat", language), results("main", main, "chat", language),
            results("main", engine, "nochat", language), results("main", ["casterwall-builtin", "multitwitch-webkit", "viewgrid-webkit"], "chat", language),
            results("supplement", [*main, "viewgrid-chrome", "viewgrid-webkit"], "nochat", language),
            results("supplement", [*main, "viewgrid-chrome", "viewgrid-webkit"], "chat", language),
            conditions("main", language), conditions("supplement", language), counted("main", language), counted("supplement", language),
        ):
            print(part)


if __name__ == "__main__":
    charts()
    tables()
