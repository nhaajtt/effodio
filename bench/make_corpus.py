"""Builds the public benchmark corpus from nothing but generated text and pictures (no private or third-party files).

    python bench/make_corpus.py <output folder> [--seed 1]

Writes <output>/files/... and <output>/queries.json. Eight kinds of short document, twelve of each, in English and in
Vietnamese; each document is about one named thing (a street, a vendor, a city, a person, a device). A query asks about
that thing in other words than the document uses, so a word match alone does not answer it, and the twelve documents of
a kind share the same sentence shape, so only the name tells them apart. Queries come in three styles ("natural": a
sentence; "keywords": a few words; "cross": a sentence in the other language than the document), and some have no answer on purpose.
"""
import json
import random
import sys
import zipfile
from pathlib import Path

STREETS_EN = ["Elm Street", "Maple Avenue", "Cedar Lane", "Birch Road", "Willow Court", "Aspen Way", "Hazel Drive",
              "Juniper Street", "Poplar Avenue", "Spruce Lane", "Alder Road", "Linden Court"]
STREETS_VI = ["đường Lê Lợi", "đường Trần Phú", "đường Hoa Lư", "đường Nguyễn Trãi", "đường Pasteur", "đường Hùng Vương",
              "đường Cô Giang", "đường Bạch Đằng", "đường Võ Thị Sáu", "đường Điện Biên Phủ", "đường Hai Bà Trưng",
              "đường Lý Tự Trọng"]
VENDORS = ["Northwind Plumbing", "Bluebird Repairs", "Harbor Heating", "Summit Home Care", "Lantern Services",
           "Copperfield Trades", "Redwood Mechanical", "Silverline Fixers", "Orchard Handyman", "Pinecrest Utilities",
           "Meadowbrook Works", "Stonebridge Plumbers"]
CITIES_EN = ["Denver", "Lisbon", "Kyoto", "Oslo", "Cusco", "Nairobi", "Hobart", "Reykjavik", "Marrakesh", "Tbilisi",
             "Valparaiso", "Zagreb"]
CITIES_VI = ["Đà Lạt", "Sa Pa", "Huế", "Hà Giang", "Mộc Châu", "Phú Quốc", "Quy Nhơn", "Tam Đảo", "Bà Nà", "Côn Đảo",
             "Cát Bà", "Pù Luông"]
FIRST_EN = ["Alice", "Bruno", "Carla", "Dmitri", "Elena", "Farid", "Greta", "Hector", "Ingrid", "Jamal", "Keiko",
            "Lars", "Maya", "Nikolai", "Olga", "Pedro", "Quinn", "Rosa", "Sven", "Tara", "Umar", "Vera", "Walter",
            "Ximena", "Yusuf", "Zoe", "Anton", "Bianca", "Cyrus", "Dalia", "Emil", "Fiona", "Gideon", "Hana", "Ivan",
            "Julia", "Kofi", "Leila", "Marco", "Nadia", "Oscar", "Priya", "Rafael", "Selma", "Tomas", "Uma", "Victor",
            "Wanda"]
FIRST_VI = ["Minh Anh", "Bảo Châu", "Gia Hân", "Khánh Linh", "Thùy Dương", "Quốc Bảo", "Hoàng Nam", "Ngọc Lan",
            "Phương Thảo", "Đức Huy", "Thanh Tùng", "Mai Phương", "Tuấn Kiệt", "Diệu Linh", "Anh Khoa", "Hải Yến",
            "Văn Toàn", "Bích Ngọc", "Trọng Nghĩa", "Kim Ngân", "Hữu Phước", "Lan Chi", "Công Minh", "Thu Hiền",
            "Đình Long", "Xuân Mai", "Việt Hùng", "Hồng Nhung", "Thế Anh", "Cẩm Tú", "Duy Khánh", "Yến Nhi",
            "Trung Kiên", "Thảo Vy", "Nhật Minh", "Quỳnh Anh", "Gia Bảo", "Tuyết Mai", "Hoài Nam", "Kiều Oanh",
            "Phúc Lâm", "Ánh Tuyết", "Minh Khôi", "Bảo Trâm", "Đăng Khoa", "Như Quỳnh", "Tiến Dũng", "Lệ Quyên"]
DEVICES_EN = ["blender", "robot vacuum", "electric kettle", "air fryer", "hair dryer", "rice cooker", "toaster oven",
              "desk lamp", "space heater", "coffee grinder", "steam iron", "stand mixer"]
DEVICES_VI = ["máy xay sinh tố", "robot hút bụi", "ấm đun siêu tốc", "nồi chiên không dầu", "máy sấy tóc",
              "nồi cơm điện", "lò nướng điện", "đèn bàn", "máy sưởi", "máy xay cà phê", "bàn là hơi nước", "máy trộn bột"]

# kind: (documents in en, vi), (natural query en, vi), (keyword query en, vi). {e} is the thing's name.
KINDS = {
    "lease": dict(
        en=("Rental agreement for {e}. Monthly rent is {a} dollars. The tenant must give {b} days of written notice "
            "before ending the tenancy. Pets are not allowed without the landlord's permission."),
        vi=("Hợp đồng thuê nhà tại {e}. Tiền thuê mỗi tháng là {a} đô la. Người thuê phải báo trước bằng văn bản {b} "
            "ngày trước khi chấm dứt hợp đồng. Không được nuôi thú cưng nếu chủ nhà chưa đồng ý."),
        qen="how early do I have to warn the landlord before I leave {e}", qvi="phải báo trước cho chủ nhà bao lâu khi dọn khỏi {e}",
        ken="{e} notice before leaving", kvi="{e} báo trước dọn đi", ext="docx"),
    "invoice": dict(
        en=("Invoice {a} from {e}. Service: replaced the broken water heater in the kitchen. Labour and parts came to "
            "{b} dollars. Payment is due within 30 days."),
        vi=("Hóa đơn {a} của {e}. Dịch vụ: thay bình nước nóng bị hỏng trong bếp. Công và linh kiện hết {b} đô la. "
            "Hạn thanh toán trong 30 ngày."),
        qen="how much did {e} charge to swap the broken boiler", qvi="{e} tính bao nhiêu tiền để thay máy nước nóng hỏng",
        ken="{e} water heater cost", kvi="{e} bình nước nóng chi phí", ext="txt"),
    "trip": dict(
        en=("Trip diary, {e}. We got up before dawn, climbed to the summit and watched the sun rise above the clouds. "
            "In the afternoon it rained and we stayed in a cafe."),
        vi=("Nhật ký chuyến đi {e}. Chúng tôi dậy trước bình minh, leo lên đỉnh và ngắm mặt trời mọc trên biển mây. "
            "Chiều trời mưa nên cả nhóm ngồi trong quán cà phê."),
        qen="watching the sun come up from the top of a hill near {e}", qvi="ngắm mặt trời lên từ trên cao ở {e}",
        ken="{e} sunrise summit", kvi="{e} bình minh đỉnh", ext="md"),
    "meeting": dict(
        en=("Meeting notes with {e}. We agreed to push the product launch back by {b} weeks because testing is not "
            "finished. {e} will update the schedule."),
        vi=("Biên bản họp với {e}. Cả nhóm thống nhất lùi ngày ra mắt sản phẩm {b} tuần vì việc kiểm thử chưa xong. "
            "{e} sẽ cập nhật lịch."),
        qen="when are we delaying the release, from the talk with {e}", qvi="lịch ra mắt bị hoãn bao lâu trong buổi họp với {e}",
        ken="{e} launch delay", kvi="{e} hoãn ra mắt", ext="txt"),
    "recipe": dict(
        en=("{e}'s pancake recipe. Whisk {b} eggs with milk, add flour and a pinch of salt, and fry in butter until "
            "golden on both sides."),
        vi=("Công thức bánh kếp của {e}. Đánh {b} quả trứng với sữa, thêm bột mì và một chút muối, rồi chiên với bơ "
            "đến khi vàng hai mặt."),
        qen="how to make thin breakfast cakes the way {e} does", qvi="cách làm món bánh ăn sáng chiên mỏng như {e}",
        ken="{e} pancake", kvi="{e} bánh kếp", ext="md"),
    "training": dict(
        en=("{e}'s training log. Ran {b} kilometres in thirty minutes, then stretched. The left knee felt sore on the "
            "downhill."),
        vi=("Nhật ký tập luyện của {e}. Chạy {b} cây số trong ba mươi phút rồi giãn cơ. Đầu gối trái hơi đau khi "
            "chạy xuống dốc."),
        qen="which workout notes mention a sore leg joint, {e}'s", qvi="ghi chép tập luyện của {e} có nhắc đến đau khớp chân",
        ken="{e} knee pain", kvi="{e} đau đầu gối", ext="txt"),
    "warranty": dict(
        en=("Warranty card for the {e}. Repairs are covered for {b} years. Damage from water or from drops is not "
            "covered."),
        vi=("Phiếu bảo hành {e}. Sửa chữa được bảo hành {b} năm. Hư hỏng do nước hoặc do va đập không được bảo hành."),
        qen="does the guarantee on the {e} cover getting it wet", qvi="bảo hành {e} có tính trường hợp bị ướt không",
        ken="{e} warranty water", kvi="{e} bảo hành nước", ext="docx"),
    "dentist": dict(
        en=("Appointment reminder: {e} has a dentist visit on day {b} of next month. Bring the insurance card and "
            "arrive ten minutes early."),
        vi=("Nhắc lịch hẹn: {e} có lịch khám răng vào ngày {b} tháng sau. Mang theo thẻ bảo hiểm và đến sớm mười "
            "phút."),
        qen="when is {e} seeing the tooth doctor", qvi="{e} đi khám răng khi nào",
        ken="{e} dentist date", kvi="{e} khám răng ngày", ext="txt"),
}

# Questions about things that are in no file.
NO_ANSWER = [
    ("en", "quarterly tax return for the Mars colony"), ("en", "lyrics of the national anthem of Atlantis"),
    ("en", "wiring diagram of a nuclear submarine"), ("en", "chess opening named after my cat"),
    ("en", "minutes of the dragon council"), ("en", "spare parts list for a steam locomotive"),
    ("en", "telephone bill for the lighthouse on the moon"), ("en", "map of the underground city of Atlantis"),
    ("en", "recipe for dinosaur soup"), ("en", "passport of a fictional astronaut"),
    ("en", "exam results of wizard school"), ("en", "price list for unicorn feed"),
    ("vi", "tờ khai thuế quý của thuộc địa trên sao Hỏa"), ("vi", "lời bài quốc ca của vương quốc dưới đáy biển"),
    ("vi", "sơ đồ dây điện của tàu ngầm hạt nhân"), ("vi", "thế cờ mang tên con mèo của tôi"),
    ("vi", "biên bản họp hội đồng loài rồng"), ("vi", "danh sách phụ tùng đầu máy hơi nước"),
    ("vi", "hóa đơn điện thoại của ngọn hải đăng trên mặt trăng"), ("vi", "bản đồ thành phố dưới lòng đất"),
    ("vi", "công thức nấu súp khủng long"), ("vi", "hộ chiếu của phi hành gia trong truyện"),
    ("vi", "điểm thi của trường phù thủy"), ("vi", "bảng giá thức ăn cho kỳ lân"),
]

SCENES = [  # name for the file, what a person would ask for, the drawing
    ("sun-over-sea", "a yellow sun above a blue sea", "sea"),
    ("lone-tree", "a single green tree on a hill", "tree"),
    ("red-house", "a red house with a triangular roof", "house"),
    ("night-moon", "a white moon in a dark night sky", "moon"),
    ("snow-peak", "a snowy mountain peak under a blue sky", "peak"),
    ("orange-boat", "an orange sailing boat on water", "boat"),
    ("flower-field", "a field with many pink flowers", "flowers"),
    ("black-cat", "a black cat sitting on a wall", "cat"),
]


def docx(path: Path, text: str):
    body = "".join(f"<w:p><w:r><w:t xml:space=\"preserve\">{part}</w:t></w:r></w:p>"
                   for part in text.replace("&", "&amp;").replace("<", "&lt;").split(". "))
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("[Content_Types].xml", '<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>')
        z.writestr("_rels/.rels", '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>')
        z.writestr("word/document.xml", '<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>' + body + "</w:body></w:document>")


def draw(path: Path, scene: str):
    from PIL import Image, ImageDraw
    img = Image.new("RGB", (512, 384), (255, 255, 255))
    d = ImageDraw.Draw(img)
    if scene == "sea":
        d.rectangle([0, 0, 512, 384], fill=(170, 210, 245)); d.rectangle([0, 200, 512, 384], fill=(20, 80, 190))
        d.ellipse([200, 60, 312, 172], fill=(255, 215, 0))
    elif scene == "tree":
        d.rectangle([0, 0, 512, 384], fill=(190, 225, 250)); d.ellipse([-100, 260, 612, 600], fill=(90, 160, 70))
        d.rectangle([240, 150, 272, 300], fill=(110, 70, 30)); d.ellipse([170, 40, 342, 200], fill=(20, 120, 30))
    elif scene == "house":
        d.rectangle([0, 0, 512, 384], fill=(200, 230, 255)); d.rectangle([140, 170, 372, 330], fill=(200, 30, 30))
        d.polygon([(120, 170), (256, 70), (392, 170)], fill=(120, 20, 20)); d.rectangle([230, 250, 280, 330], fill=(60, 40, 20))
    elif scene == "moon":
        d.rectangle([0, 0, 512, 384], fill=(8, 10, 40)); d.ellipse([200, 100, 320, 220], fill=(245, 245, 235))
        for x, y in [(60, 50), (420, 80), (100, 300), (460, 280), (350, 40)]:
            d.ellipse([x, y, x + 4, y + 4], fill=(255, 255, 255))
    elif scene == "peak":
        d.rectangle([0, 0, 512, 384], fill=(120, 180, 240)); d.polygon([(40, 384), (256, 60), (480, 384)], fill=(110, 110, 120))
        d.polygon([(200, 140), (256, 60), (312, 140), (280, 125), (256, 150), (230, 125)], fill=(255, 255, 255))
    elif scene == "boat":
        d.rectangle([0, 0, 512, 384], fill=(200, 230, 250)); d.rectangle([0, 260, 512, 384], fill=(30, 100, 180))
        d.polygon([(256, 80), (256, 240), (370, 240)], fill=(255, 140, 0)); d.polygon([(170, 250), (400, 250), (360, 300), (210, 300)], fill=(90, 50, 20))
    elif scene == "flowers":
        d.rectangle([0, 0, 512, 384], fill=(150, 210, 120))
        for i in range(30):
            x, y = (i * 97) % 480 + 12, (i * 53) % 330 + 30
            d.ellipse([x, y, x + 26, y + 26], fill=(240, 100, 170)); d.ellipse([x + 9, y + 9, x + 17, y + 17], fill=(255, 220, 60))
    elif scene == "cat":
        d.rectangle([0, 0, 512, 384], fill=(190, 150, 120)); d.rectangle([0, 270, 512, 384], fill=(110, 90, 80))
        d.ellipse([170, 160, 340, 300], fill=(10, 10, 10)); d.ellipse([200, 100, 310, 200], fill=(10, 10, 10))
        d.polygon([(205, 120), (215, 70), (240, 105)], fill=(10, 10, 10)); d.polygon([(270, 105), (295, 70), (305, 120)], fill=(10, 10, 10))
        d.ellipse([225, 135, 240, 150], fill=(250, 220, 40)); d.ellipse([270, 135, 285, 150], fill=(250, 220, 40))
    # A little grain, like a photograph; flat pictures under 4 KB are skipped as icons.
    import random as _r
    grain = _r.Random(7)
    px = img.load()
    for _ in range(9000):
        x, y = grain.randrange(512), grain.randrange(384)
        r, g, b = px[x, y]
        k = grain.randint(-14, 14)
        px[x, y] = (max(0, min(255, r + k)), max(0, min(255, g + k)), max(0, min(255, b + k)))
    img.save(path, quality=88)


def main():
    out = Path(sys.argv[1])
    seed = int(sys.argv[sys.argv.index("--seed") + 1]) if "--seed" in sys.argv else 1
    rng = random.Random(seed)
    lists = {
        "lease": (STREETS_EN, STREETS_VI), "invoice": (VENDORS, VENDORS), "trip": (CITIES_EN, CITIES_VI),
        "warranty": (DEVICES_EN, DEVICES_VI),
    }
    people_kinds = ["meeting", "recipe", "training", "dentist"]
    for i, kind in enumerate(people_kinds):
        lists[kind] = (FIRST_EN[i * 12:(i + 1) * 12], FIRST_VI[i * 12:(i + 1) * 12])
    files = out / "files"
    queries = []
    for kind, spec in KINDS.items():
        for lang_index, lang in enumerate(["en", "vi"]):
            folder = files / lang / kind
            folder.mkdir(parents=True, exist_ok=True)
            for number, entity in enumerate(lists[kind][lang_index]):
                a, b = rng.randint(300, 2400), rng.randint(2, 9)
                if kind == "lease":
                    b = rng.choice([30, 45, 60, 90])
                if kind == "invoice":
                    a, b = f"INV-{rng.randint(1000, 9999)}", rng.randint(180, 1400)
                if kind == "dentist":
                    b = rng.randint(2, 28)
                text = spec[lang].format(e=entity, a=a, b=b)
                name = f"{entity}.{spec['ext']}".replace(" ", "-")
                path = folder / name
                if spec["ext"] == "docx":
                    docx(path, text)
                else:
                    path.write_text(text + "\n", encoding="utf-8")
                rel = f"{lang}/{kind}/{name}"
                other = "vi" if lang == "en" else "en"
                for style, key, qlang in (("natural", "q" + lang, lang), ("keywords", "k" + lang, lang),
                                          ("cross", "q" + other, other)):
                    queries.append({"lang": qlang, "style": style, "kind": kind, "q": spec[key].format(e=entity),
                                    "expect": rel,
                                    # A vendor's name is the same in both languages: either invoice is an answer.
                                    "also": [f"{other}/{kind}/{name}"] if lists[kind][0] is lists[kind][1] else []})
    for lang, q in NO_ANSWER:
        queries.append({"lang": lang, "style": "natural", "kind": "none", "q": q, "expect": None, "also": []})
    try:
        pics = files / "pictures"
        pics.mkdir(parents=True, exist_ok=True)
        for name, ask, scene in SCENES:
            draw(pics / f"{name}.jpg", scene)
            queries.append({"lang": "en", "style": "natural", "kind": "picture", "q": ask, "expect": f"pictures/{name}.jpg", "also": []})
    except ImportError:
        print("Pillow is missing: no pictures", file=sys.stderr)
    rng.shuffle(queries)
    for number, item in enumerate(queries):
        item["id"] = number
    (out / "queries.json").write_text(json.dumps(queries, ensure_ascii=False, indent=1), encoding="utf-8")
    print(f"{sum(1 for _ in files.rglob('*') if _.is_file())} files, {len(queries)} queries")


if __name__ == "__main__":
    main()
