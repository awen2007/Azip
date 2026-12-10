import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "design" / "azip-icons"
PAGES = OUT / "pages"
PAGES.mkdir(parents=True, exist_ok=True)

BLUE = "#1768C7"
WHITE = "#FFFFFFF5"
SYMBOL_SHADOW = {"blur": 12, "color": "#0B4C8A24", "offset": [0, 7]}


def solid(color):
    return {"type": "solid", "color": color}


def shape(element_id, bounds, name="rect", fill=WHITE, **extra):
    item = {
        "elementId": element_id,
        "elementType": "shape",
        "bounds": bounds,
        "shapeName": name,
        "fill": fill,
    }
    item.update(extra)
    return item


def text(element_id, bounds, value, size, color="#152238", bold=False, **extra):
    content = {
        "text": value,
        "fontSize": size,
        "fontFamily": "MiSans",
        "color": color,
        "bold": bold,
        "align": ["left", "top"],
        "wrap": False,
    }
    content.update(extra)
    return {
        "elementId": element_id,
        "elementType": "text",
        "bounds": bounds,
        "content": content,
    }


def base_elements():
    squircle = (
        "M256,0 H768 C909,0 1024,115 1024,256 V768 "
        "C1024,909 909,1024 768,1024 H256 C115,1024 0,909 0,768 "
        "V256 C0,115 115,0 256,0 Z"
    )
    return [
        shape(
            "base",
            [0, 0, 1024, 1024],
            "custom",
            {
                "type": "gradient",
                "gradientType": "linear",
                "angle": 135,
                "stops": [
                    {"position": 0, "color": "#3167F6"},
                    {"position": 0.55, "color": "#1678E5"},
                    {"position": 1, "color": "#078FCF"},
                ],
            },
            viewBox=[1024, 1024],
            path=squircle,
            border={"style": "solid", "width": 2, "color": "#FFFFFF30"},
            shadow={"blur": 24, "color": "#0B4C8A2E", "offset": [0, 12]},
        ),
        shape(
            "top-light",
            [100, 20, 824, 430],
            "ellipse",
            {
                "type": "gradient",
                "gradientType": "radial",
                "stops": [
                    {"position": 0, "color": "#FFFFFF24"},
                    {"position": 1, "color": "#FFFFFF00"},
                ],
            },
        ),
    ]


def zipper(prefix, xs, ys, pull, vertical=True):
    items = []
    if vertical:
        items.append(shape(prefix + "-spine", [498, 315, 20, 345], "roundRect", solid(BLUE), adjustments=[50000]))
        for index, y in enumerate(ys):
            x = xs[index % len(xs)]
            items.append(shape(
                f"{prefix}-tooth-{index}",
                [x, y, 58, 20],
                "roundRect",
                solid(BLUE),
                adjustments=[40000],
            ))
    items.append(shape(prefix + "-pull", pull, "roundRect", solid(BLUE), adjustments=[24000]))
    px, py, pw, ph = pull
    items.append(shape(
        prefix + "-pull-hole",
        [px + pw * 0.33, py + ph * 0.25, pw * 0.34, ph * 0.34],
        "roundRect",
        solid(WHITE),
        adjustments=[30000],
    ))
    return items


def icon_a():
    items = base_elements()
    items.append(shape(
        "letter-a",
        [162, 162, 700, 700],
        "custom",
        solid(WHITE),
        viewBox=[1000, 1000],
        path=(
            "M500,60 L870,920 L680,920 L605,705 L395,705 L320,920 L130,920 Z "
            "M500,330 L425,560 L575,560 Z"
        ),
        shadow=SYMBOL_SHADOW,
    ))
    items.extend(zipper("a-zip", [462, 504], [340, 388, 436, 484, 532, 580], [458, 620, 108, 130]))
    return items


def icon_b():
    items = base_elements()
    bracket = (
        "M300,0 H180 C80,0 0,80 0,180 V420 C0,520 80,600 180,600 H300 "
        "V480 H210 C170,480 140,450 140,410 V190 C140,150 170,120 210,120 H300 Z"
    )
    items.append(shape(
        "left-bracket", [176, 212, 288, 600], "custom", solid(WHITE),
        viewBox=[300, 600], path=bracket, shadow=SYMBOL_SHADOW,
    ))
    items.append(shape(
        "right-bracket", [560, 212, 288, 600], "custom", solid(WHITE),
        viewBox=[300, 600], path=bracket, flip=[True, False], shadow=SYMBOL_SHADOW,
    ))
    items.append(shape("b-spine", [502, 340, 20, 330], "roundRect", solid(WHITE), adjustments=[50000]))
    for index, y in enumerate([365, 413, 461, 509, 557]):
        x = 462 if index % 2 == 0 else 514
        items.append(shape(
            f"b-tooth-{index}", [x, y, 50, 18], "roundRect", solid(WHITE), adjustments=[40000],
        ))
    items.append(shape("b-pull", [462, 610, 100, 120], "roundRect", solid(WHITE), adjustments=[24000]))
    items.append(shape("b-pull-hole", [495, 640, 34, 40], "roundRect", solid(BLUE), adjustments=[30000]))
    return items


def icon_c():
    items = base_elements()
    items.append(shape(
        "letter-z",
        [190, 180, 644, 664],
        "custom",
        solid(WHITE),
        viewBox=[1000, 1000],
        path="M80,80 H920 V260 L460,740 H920 V920 H80 V740 L540,260 H80 Z",
        shadow=SYMBOL_SHADOW,
    ))
    items.append({
        "elementId": "z-spine",
        "elementType": "line",
        "bounds": [400, 340, 220, 300],
        "viewBox": [220, 300],
        "points": "220,0 0,300",
        "curve": "sharp",
        "border": {"style": "solid", "width": 18, "color": BLUE},
    })
    for index in range(7):
        t = index / 6
        cx = 620 - 220 * t
        cy = 340 + 300 * t
        items.append(shape(
            f"z-tooth-{index}",
            [cx - 32, cy - 9, 64, 18],
            "roundRect",
            solid(BLUE),
            adjustments=[40000],
            rotation=-45,
        ))
    items.append(shape("z-pull", [380, 610, 96, 116], "roundRect", solid(BLUE), adjustments=[24000]))
    items.append(shape("z-pull-hole", [412, 639, 32, 38], "roundRect", solid(WHITE), adjustments=[30000]))
    return items


CONCEPTS = {"a": icon_a, "b": icon_b, "c": icon_c}


def transformed(concept, x, y, size, prefix):
    ratio = size / 1024
    output = []
    for source in CONCEPTS[concept]():
        item = dict(source)
        item["elementId"] = f"{prefix}-{source['elementId']}"
        item["bounds"] = [round(v * ratio, 3) for v in source["bounds"]]
        item["bounds"][0] += x
        item["bounds"][1] += y
        if "shadow" in item:
            shadow = dict(item["shadow"])
            shadow["blur"] = round(shadow["blur"] * ratio, 3)
            shadow["offset"] = [round(v * ratio, 3) for v in shadow["offset"]]
            item["shadow"] = shadow
        if "border" in item and "width" in item["border"]:
            item["border"] = dict(item["border"])
            item["border"]["width"] = round(item["border"]["width"] * ratio, 3)
        output.append(item)
    return output


comparison = [
    text("title", [64, 48, 600, 52], "AZip 图标方向", 40, bold=True),
    text("subtitle", [64, 108, 700, 30], "原生矢量几何 · 64 / 32 px 缩小检查", 18, color="#667085"),
    shape("divider", [590, 160, 1, 750], "rect", solid("#D9DEE7")),
    text("a-label", [80, 656, 460, 40], "01  A / 拉链", 28, bold=True),
    text("a-recommended", [310, 663, 80, 26], "推荐", 17, color="#1768C7", bold=True),
    text("a-desc", [80, 704, 460, 52], "品牌首字母与压缩语义结合，轮廓最清晰。", 17, color="#667085", wrap=True, lineHeight=1.45),
    text("b-label", [640, 466, 340, 34], "02  收合括号", 24, bold=True),
    text("b-desc", [640, 506, 340, 30], "两侧向中央收合，强调压缩动作。", 16, color="#667085"),
    text("c-label", [640, 846, 360, 34], "03  Z / 拉链折线", 24, bold=True),
    text("c-desc", [640, 886, 360, 54], "用 Zip 首字母形成更锐利的识别符号。", 16, color="#667085", wrap=True, lineHeight=1.4),
    shape("dark-test", [0, 770, 590, 254], "rect", solid("#101820")),
    text("dock-label", [64, 796, 200, 24], "Dock / 64 px", 15, color="#B8C4D2"),
    text("finder-label", [360, 796, 200, 24], "Finder / 32 px", 15, color="#B8C4D2"),
]
comparison += transformed("a", 70, 160, 480, "hero-a")
comparison += transformed("b", 640, 150, 300, "hero-b")
comparison += transformed("c", 640, 530, 300, "hero-c")
for concept, x in zip(("a", "b", "c"), (64, 160, 256)):
    comparison += transformed(concept, x, 850, 64, f"dock-{concept}")
for concept, x in zip(("a", "b", "c"), (360, 416, 472)):
    comparison += transformed(concept, x, 866, 32, f"finder-{concept}")

pages = [{
    "pageType": "content",
    "background": solid("#F5F6F8"),
    "elements": comparison,
}]
for concept in ("a", "b", "c"):
    pages.append({
        "pageType": "content",
        "background": solid("#FFFFFF00"),
        "elements": transformed(concept, 100, 100, 824, f"full-{concept}"),
    })

for index, page in enumerate(pages, 1):
    (PAGES / f"{index}-icon.page").write_text(
        json.dumps(page, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )

main = {
    "version": "v2",
    "title": "AZip macOS 应用图标方案",
    "size": [1024, 1024],
    "theme": {
        "colors": {"primary": "#1768C7", "text": "#152238"},
        "textStyles": {"body": {"fontSize": 17, "color": "#667085"}},
    },
    "pages": [f"pages/{index}-icon.page" for index in range(1, 5)],
}
(OUT / "azip-icon-concepts.kanva.pptd").write_text(
    json.dumps(main, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
)
print(OUT / "azip-icon-concepts.kanva.pptd")
