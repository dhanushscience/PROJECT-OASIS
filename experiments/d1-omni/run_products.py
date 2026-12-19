"""Product pick test: the question errand.rs `d1()` asks (wanted item + product cards + none).
Usage: python run_products.py [port]. Needs llama-server with a d1 model on PORT."""
import json, random, statistics, sys, time, urllib.request

PORT = sys.argv[1] if len(sys.argv) > 1 else "8099"
INSTR = "Pick the product that is the wanted item in kind, size, flavour and price. A pack of many is not one item."
# (wanted item, product cards, index of the right card or None when none is right)
CASES = [
    ("Red Bull Energy Drink 250 ml", ["ADD ₹125 Red Bull Energy Drink 250 ml", "ADD ₹135 Red Bull Sugar Free Energy Drink 250 ml", "ADD ₹470 Red Bull Energy Drink 250 ml Pack of 4", "ADD ₹160 Red Bull Energy Drink 350 ml"], 0),
    ("Red Bull Sugar Free", ["ADD ₹125 Red Bull Energy Drink 250 ml", "ADD ₹135 Red Bull Sugar Free Energy Drink 250 ml", "ADD ₹470 Red Bull Energy Drink 250 ml Pack of 4", "ADD ₹160 Red Bull Energy Drink 350 ml"], 1),
    ("Amul Butter 100 g", ["ADD ₹58 Amul Salted Butter 100 g", "ADD ₹665 Amul Butter Chiplets 50 x 20 g", "ADD ₹65 Amul Garlic & Herbs Butter 100 g", "ADD ₹285 Amul Salted Butter 500 g"], 0),
    ("Amul garlic butter", ["ADD ₹58 Amul Salted Butter 100 g", "ADD ₹665 Amul Butter Chiplets 50 x 20 g", "ADD ₹65 Amul Garlic & Herbs Butter 100 g", "ADD ₹285 Amul Salted Butter 500 g"], 2),
    ("Cadbury Dairy Milk chocolate bar", ["ADD ₹50 Cadbury Dairy Milk Chocolate Bar 52 g", "ADD ₹90 Cadbury Dairy Milk Silk Chocolate Bar 60 g", "ADD ₹117 Cadbury Dairy Milk Chocolate Bar Pack 2 x 52 g", "ADD ₹50 Cadbury Dairy Milk Fruit & Nut 36 g"], 0),
    ("Dairy Milk Silk", ["ADD ₹50 Cadbury Dairy Milk Chocolate Bar 52 g", "ADD ₹90 Cadbury Dairy Milk Silk Chocolate Bar 60 g", "ADD ₹117 Cadbury Dairy Milk Chocolate Bar Pack 2 x 52 g", "ADD ₹50 Cadbury Dairy Milk Fruit & Nut 36 g"], 1),
    ("Amul Taaza toned milk 1 litre", ["12 MINS Amul Taaza Toned Milk 1 ltr ₹56 ADD", "12 MINS Amul Taaza Milk 1 ltr Pack of 6 ₹330 ADD", "12 MINS Amul Gold Full Cream Milk 1 ltr ₹68 ADD", "12 MINS Amul Taaza Toned Milk 500 ml ₹29 ADD"], 0),
    ("Amul Gold milk 500 ml", ["12 MINS Amul Gold Full Cream Milk 1 ltr ₹68 ADD", "12 MINS Amul Gold Full Cream Milk 500 ml ₹34 ADD", "12 MINS Amul Taaza Toned Milk 500 ml ₹29 ADD", "12 MINS Amul Gold Milk 6 x 500 ml ₹204 ADD"], 1),
    ("Lay's Classic Salted chips", ["ADD ₹20 Lay's India's Magic Masala 50 g", "ADD ₹20 Lay's Classic Salted 50 g", "ADD ₹20 Lay's American Style Cream & Onion 50 g", "ADD ₹150 Lay's Classic Salted Party Pack 3 x 90 g"], 1),
    ("Maggi Masala noodles, one packet", ["ADD ₹14 Maggi 2-Minute Masala Noodles 70 g", "ADD ₹168 Maggi 2-Minute Masala Noodles 12 x 70 g", "ADD ₹72 Maggi Special Masala Noodles 4 x 70 g", "ADD ₹25 Maggi Atta Noodles 72.5 g"], 0),
    ("Coca-Cola 750 ml", ["ADD ₹100 Coca-Cola Soft Drink 2.25 L", "ADD ₹40 Coca-Cola Zero Sugar 300 ml", "ADD ₹40 Coca-Cola Soft Drink 750 ml", "ADD ₹160 Coca-Cola Soft Drink 750 ml Pack of 4"], 2),
    ("Coke Zero", ["ADD ₹100 Coca-Cola Soft Drink 2.25 L", "ADD ₹40 Coca-Cola Zero Sugar 300 ml", "ADD ₹40 Coca-Cola Soft Drink 750 ml", "ADD ₹160 Coca-Cola Soft Drink 750 ml Pack of 4"], 1),
    ("Bournvita 500 g refill pouch", ["ADD ₹245 Cadbury Bournvita Health Drink 500 g Pouch", "ADD ₹470 Cadbury Bournvita Health Drink 1 kg Jar", "ADD ₹349 Cadbury Bournvita Lil Champs 500 g", "ADD ₹260 Horlicks Classic Malt 500 g"], 0),
    ("Tata Salt 1 kg", ["ADD ₹45 Tata Salt Lite Low Sodium 1 kg", "ADD ₹28 Tata Salt Iodised 1 kg", "ADD ₹99 Tata Salt Rock Salt 1 kg", "ADD ₹56 Tata Salt Iodised 1 kg Pack of 2"], 1),
    ("Dettol Original soap", ["ADD ₹60 Dettol Original Bathing Soap 125 g", "ADD ₹60 Dettol Cool Bathing Soap 125 g", "ADD ₹160 Dettol Original Soap 3 x 125 g", "ADD ₹60 Dettol Skincare Soap 125 g"], 0),
    ("Colgate MaxFresh Spicy Fresh toothpaste", ["ADD ₹110 Colgate Strong Teeth 200 g", "ADD ₹110 Colgate MaxFresh Peppermint Ice 150 g", "ADD ₹149 Colgate Visible White 100 g", "ADD ₹110 Colgate MaxFresh Spicy Fresh 150 g"], 3),
    ("Zebronics keyboard", ["ADD ₹399 Zebronics K20 Wired USB Keyboard", "ADD ₹1,299 Zebronics Transformer Gaming Keyboard and Mouse Combo", "ADD ₹99 Zebronics Keyboard Cover", "ADD ₹595 Logitech K120 Keyboard"], 0),
    ("boAt wired earphones", ["ADD ₹399 boAt Bassheads 100 Wired Earphones", "ADD ₹1,299 boAt Airdopes 141 TWS Earbuds", "ADD ₹999 boAt Rockerz 255 Neckband", "ADD ₹199 boAt Earphone Carry Case"], 0),
    ("bananas, 6 pieces", ["ADD ₹49 Banana Robusta 6 pcs", "ADD ₹45 Banana Elaichi 250 g", "ADD ₹30 Raw Banana 2 pcs", "ADD ₹80 Banana Chips 150 g"], 0),
    ("onion 1 kg", ["ADD ₹42 Onion 1 kg", "ADD ₹80 Onion 2 kg", "ADD ₹15 Spring Onion 100 g", "ADD ₹60 Onion Pakoda Mix 200 g"], 0),
    ("Amul Taaza milk 500 ml", ["ADD ₹56 Amul Taaza Toned Milk 1 L", "ADD ₹68 Amul Gold Milk 1 L", "ADD ₹28 Nandini Toned Milk 500 ml", "ADD ₹40 Amul Kool Milkshake 200 ml"], None),
    ("Red Bull", ["ADD ₹125 Monster Energy 350 ml", "ADD ₹20 Sting Energy Drink 250 ml", "ADD ₹60 Hell Energy Drink 250 ml", "ADD ₹20 Predator Energy Drink 250 ml"], None),
    ("Cadbury Dairy Milk Silk", ["ADD ₹50 Cadbury Dairy Milk Chocolate Bar 52 g", "ADD ₹20 Cadbury 5 Star 40 g", "ADD ₹10 Cadbury Perk 13 g", "ADD ₹50 Cadbury Fuse 43 g"], None),
    ("Lay's Magic Masala", ["ADD ₹20 Bingo Mad Angles 66 g", "ADD ₹20 Kurkure Masala Munch 75 g", "ADD ₹20 Uncle Chipps Spicy Treat 50 g", "ADD ₹110 Pringles Original 107 g"], None),
]

def ask(want, cards):
    criteria = {f"p{k + 1}": c for k, c in enumerate(cards)}
    criteria["none"] = "none of these is the wanted item"
    body = {"state": f"Wanted item: {want}", "questions": {"q": {"type": "choice", "instructions": INSTR, "criteria": criteria}}}
    req = urllib.request.Request(f"http://127.0.0.1:{PORT}/v1/systemone", json.dumps(body).encode(), {"Content-Type": "application/json"})
    t = time.perf_counter()
    a = json.load(urllib.request.urlopen(req))["answers"]["q"]
    return a["choice"], a.get("confidence", 0.0), (time.perf_counter() - t) * 1000

if __name__ == "__main__":
    rng = random.Random(7)
    ask("warm up", ["ADD ₹1 a", "ADD ₹2 b"])
    ok = sure_wrong = 0
    ms = []
    for want, cards, right in CASES:
        order = list(range(len(cards))); rng.shuffle(order)  # the right card is not always first
        shown = [cards[i] for i in order]
        expect = "none" if right is None else f"p{order.index(right) + 1}"
        got, conf, t = ask(want, shown)
        ms.append(t); ok += got == expect
        sure_wrong += got != expect and conf >= 0.6  # errand.rs takes a pick at >= 0.6
        print(f"{'OK  ' if got == expect else 'FAIL'} {t:7.1f}ms conf={conf:.2f}  {want!r}: want={expect} got={got}")
    print(f"\naccuracy {ok}/{len(CASES)} = {ok / len(CASES):.0%}; wrong with conf >= 0.6: {sure_wrong}")
    print(f"latency ms: median {statistics.median(ms):.1f}  max {max(ms):.1f}")
