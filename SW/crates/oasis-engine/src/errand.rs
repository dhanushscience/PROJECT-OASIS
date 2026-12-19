//! Errands on a website, fast (owner 2026-12-19: a Zepto order took 1.5-2 min with the goal model;
//! "a hybrid: open the link, press ADD; one model call gives the plan; any site, even Uber").
//! One call to a small fast model turns the request into a [`Plan`]: the site and its steps (add a
//! product, open the cart, fill a field, press, choose, stop). OASIS runs each step on the page the
//! OASIS Bridge reads, finds the controls by their text, and checks each product against the plan's
//! words, size and price, so that a wrong item is not added. A model only when that is not clear;
//! the goal model only when a step fails. Pure: the I/O is in `screen_control::errand`.

use serde_json::Value;

use oasis_core::voice::planner::{adds_to_cart, errand, hands_over};
use oasis_core::voice::screen::Element;

/// The fast model on Groq.
pub const MODEL: &str = "openai/gpt-oss-20b";

/// A website OASIS knows: the words that name it (also as speech recognition writes them), its home,
/// its search link (the words go after it) and its cart link ("" when the page's cart button is used).
#[derive(Debug)]
pub struct Site {
    pub name: &'static str,
    words: &'static [&'static str],
    pub home: &'static str,
    pub search: &'static str,
    pub cart: &'static str,
}

pub const SITES: &[Site] = &[
    Site { name: "zepto", words: &["zepto", "zipto", "zapto", "zeptonow", "zepta", "zetto", "zeptos"], home: "https://www.zepto.com", search: "https://www.zepto.com/search?query=", cart: "" },
    Site { name: "blinkit", words: &["blinkit", "blinket", "blink it", "grofers"], home: "https://blinkit.com", search: "https://blinkit.com/s/?q=", cart: "" },
    Site { name: "instamart", words: &["instamart", "insta mart"], home: "https://www.swiggy.com/instamart", search: "https://www.swiggy.com/instamart/search?query=", cart: "" },
    Site { name: "bigbasket", words: &["bigbasket", "big basket"], home: "https://www.bigbasket.com", search: "https://www.bigbasket.com/ps/?q=", cart: "" },
    Site { name: "jiomart", words: &["jiomart", "jio mart"], home: "https://www.jiomart.com", search: "https://www.jiomart.com/search?q=", cart: "https://www.jiomart.com/checkout/cart" },
    Site { name: "dmart", words: &["dmart", "d mart"], home: "https://www.dmart.in", search: "https://www.dmart.in/search?searchTerm=", cart: "" },
    Site { name: "amazon", words: &["amazon"], home: "https://www.amazon.in", search: "https://www.amazon.in/s?k=", cart: "https://www.amazon.in/gp/cart/view.html" },
    Site { name: "flipkart", words: &["flipkart", "flip kart"], home: "https://www.flipkart.com", search: "https://www.flipkart.com/search?q=", cart: "https://www.flipkart.com/viewcart" },
    Site { name: "nykaa", words: &["nykaa", "nyka"], home: "https://www.nykaa.com", search: "https://www.nykaa.com/search/result/?q=", cart: "" },
    Site { name: "meesho", words: &["meesho"], home: "https://www.meesho.com", search: "https://www.meesho.com/search?q=", cart: "" },
    Site { name: "uber", words: &["uber"], home: "https://m.uber.com", search: "", cart: "" },
    // WooCommerce's own product search; Cloudflare stopped a check from outside a browser (2026-12-19).
    Site { name: "robu", words: &["robu", "robo in"], home: "https://robu.in", search: "https://robu.in/?post_type=product&s=", cart: "https://robu.in/cart/" },
];

/// Lowercase words with one space between, and one at each end: " red bull 250 ml ".
fn padded(text: &str) -> String {
    let t: String = text.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    format!(" {} ", t.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn norm(text: &str) -> String {
    padded(text).trim().to_string()
}

/// The known site `text` names.
pub fn site_in(text: &str) -> Option<&'static Site> {
    let t = padded(text);
    SITES.iter().find(|s| s.words.iter().any(|w| t.contains(&format!(" {w} "))))
}

/// A request for the fast errand: an order, booking or purchase ([`errand`]), or "add" on a site
/// OASIS knows.
pub fn wanted(text: &str) -> bool {
    errand(text) || (site_in(text).is_some() && padded(text).contains(" add "))
}

/// `words` for a link: letters and digits stay, a space is "+", the rest is %XX.
pub fn query(words: &str) -> String {
    words.trim().bytes().map(|b| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else if b == b' ' { "+".into() } else { format!("%{b:02X}") }).collect()
}

pub const PLAN: &str = r#"You turn a request into the steps OASIS does on a website in the browser. Reply with JSON only:
{"site": "the website in lowercase: zepto, blinkit, instamart, bigbasket, jiomart, amazon, flipkart, uber, …", "home": "the website's address", "steps": [ … ]}
Each step is one of:
{"add": "search words: the product and brand, no size, price or count", "want": "the user's words for the item with its size, flavour and price, not the count", "qty": packs, "must": ["words every right product's name has"], "avoid": ["words in the names of near products that are wrong"], "size": "the size said (\"500 ml\", \"1 kg\") else \"\"", "max_price": the most it may cost in rupees, else 0}
{"cart": true}  - open the cart, after the last add
{"open": "https://…"}  - open a page
{"fill": "the field's label", "text": "what to type", "pick": "the suggestion to choose after typing, else \"\""}
{"press": "the button's text"}
{"choose": "what to choose among the options shown, in the user's words"}
{"stop": "what the user must check and do now"}
Rules: never pay, place the order, request a ride or book: stop before that step. A shop order is its add steps, then cart, then stop. "must" holds the product's own words from the user (brand and kind: "red bull", "milk"), short. "avoid" holds 3-6 words found only in near products that are wrong ("sugar free" when not asked, "milkshake" for milk, "pack of" when one is asked), never a word the right product's name can hold ("chips" for Lays, "cable" for a cable). Keep every item the user named, in order; with no site named, use zepto for groceries and amazon for other goods. Use {"steps": []} when the request is no task on a website.
Example: "two Dairy Milk for ₹20 and 1 L milk on Zepto" is {"site":"zepto","home":"https://www.zepto.com","steps":[{"add":"dairy milk chocolate","want":"Dairy Milk for ₹20","qty":2,"must":["dairy milk"],"avoid":["silk","fruit","oreo","bubbly","pack of"],"size":"","max_price":20},{"add":"milk","want":"1 L milk","qty":1,"must":["milk"],"avoid":["milkshake","chocolate","powder","curd","lassi"],"size":"1 l","max_price":0},{"cart":true},{"stop":"Check the cart and pay."}]}
Example: "book an Uber from Mysore Palace to Bangalore airport" is {"site":"uber","home":"https://m.uber.com","steps":[{"fill":"pickup","text":"Mysore Palace","pick":"Mysore Palace"},{"fill":"dropoff","text":"Bangalore airport","pick":"Kempegowda International Airport"},{"press":"See prices"},{"choose":"the cheapest ride"},{"stop":"Check the ride and press Request."}]}"#;

pub const PICK: &str = r#"You pick the product OASIS adds on a shop's results page. Reply with JSON only, one of:
{"add": N}  - the product #N: its card or its ADD control (or its "+" when it is in the cart already)
{"none": "short reason"}  - no product on the page fits
The product must match the wanted item in brand and kind, and in size, flavour or price when they are given. A product for the item (a charger or case for a phone) is not the item. A pack of many is not one item. Take the first product on the page that fits."#;

pub const PLUS: &str = r#"A product was just added to the cart on a shop's page. Reply with JSON only: {"press": N} for the control that adds one more of that product, or {"none": "short reason"}."#;

pub const CHOOSE: &str = r#"You pick the control OASIS presses on a web page. Reply with JSON only: {"press": N} for the control that does what the user wants, or {"none": "short reason"}. Choosing an option (a ride, a size, a seat, a time) is fine: the user still confirms later. Never a button that pays, orders, books or requests ("Pay", "Place order", "Request …")."#;

/// A size: an amount in ml (volume) or g (weight).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size(pub f64, pub &'static str);

/// One thing to buy.
#[derive(Debug, Clone, PartialEq)]
pub struct Want {
    pub search: String,
    pub want: String,
    pub qty: u32,
    pub must: Vec<String>,
    pub avoid: Vec<String>,
    pub size: Option<Size>,
    pub max_price: Option<f64>,
}

impl Want {
    /// "1 L milk ×2", for notes and the goal model.
    pub fn shown(&self) -> String {
        if self.qty > 1 { format!("{} ×{}", self.want, self.qty) } else { self.want.clone() }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Add(Want),
    Cart,
    Open(String),
    Fill { field: String, text: String, pick: String },
    Press(String),
    Choose(String),
    Stop(String),
}

impl Step {
    /// The step in words, for the goal model when it takes over.
    pub fn said(&self) -> String {
        match self {
            Step::Add(w) => format!("add {} to the cart", w.shown()),
            Step::Cart => "open the cart".into(),
            Step::Open(url) => format!("open {url}"),
            Step::Fill { field, text, pick } if pick.is_empty() => format!("type “{text}” in {field}"),
            Step::Fill { field, text, pick } => format!("type “{text}” in {field} and choose “{pick}”"),
            Step::Press(label) => format!("press “{label}”"),
            Step::Choose(what) => format!("choose {what}"),
            Step::Stop(say) => format!("then hand over: {say}"),
        }
    }
}

/// The steps for one website.
#[derive(Debug)]
pub struct Plan {
    /// A word the browser window's title holds while the site is in front.
    pub site: String,
    pub home: String,
    pub known: Option<&'static Site>,
    pub steps: Vec<Step>,
}

fn web(url: &str) -> bool {
    let u = url.trim().to_lowercase();
    (u.starts_with("https://") || u.starts_with("http://")) && u.len() > 10 && !u.contains(char::is_whitespace)
}

/// "makemytrip" for "https://www.makemytrip.com/…".
fn host_word(url: &str) -> String {
    let host = url.split("://").nth(1).unwrap_or("").split(['/', '?', '#']).next().unwrap_or("").to_lowercase();
    let labels: Vec<&str> = host.split('.').filter(|l| !["www", "m", "in", "com", "co", "org", "net"].contains(l)).collect();
    labels.first().map_or(String::new(), |l| l.to_string())
}

/// A web address in the user's words: "https://robu.in" for "… from Robu.in.".
fn address_in(text: &str) -> Option<String> {
    text.split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase())
        .find(|w| ["in", "com", "co.in", "net", "org", "io", "shop", "store"].iter().any(|t| w.strip_suffix(t).and_then(|n| n.strip_suffix('.')).is_some_and(|n| n.chars().any(char::is_alphabetic))))
        .map(|w| format!("https://{w}"))
}

/// The plan from the model's answer to [`PLAN`]; `None` when it is not that shape, holds no step,
/// or holds a step that is not known (then the goal model does the request).
pub fn plan(answer: &Value, heard: &str) -> Option<Plan> {
    let list = answer["steps"].as_array()?;
    let steps: Vec<Step> = list.iter().map(|s| step(s, heard)).collect::<Option<_>>()?;
    let adds = steps.iter().filter(|s| matches!(s, Step::Add(_))).count();
    if steps.is_empty() || steps.len() > 16 || adds > 8 {
        return None;
    }
    // A web address the user said is the site, even one the model does not know (it took Amazon
    // for Robu.in, 2026-12-19).
    let said = address_in(heard);
    let known = site_in(heard).or_else(|| if said.is_some() { None } else { site_in(answer["site"].as_str().unwrap_or("")) });
    let home = known.map_or_else(|| said.unwrap_or_else(|| answer["home"].as_str().unwrap_or("").trim().to_string()), |s| s.home.to_string());
    if !web(&home) {
        return None;
    }
    let site = known.map_or_else(|| host_word(&home), |s| s.name.to_string());
    (!site.is_empty()).then_some(Plan { site, home, known, steps })
}

fn step(s: &Value, heard: &str) -> Option<Step> {
    let text = |k: &str| s[k].as_str().map(str::trim).unwrap_or("").to_string();
    if let Some(search) = s["add"].as_str().map(str::trim) {
        if search.is_empty() || search.len() > 80 {
            return None;
        }
        let qty = s["qty"].as_u64().unwrap_or(1).clamp(1, 20) as u32;
        // The count goes to qty: "2 Dairy Milk" is "Dairy Milk" ×2.
        let said_want = text("want");
        let said_want = said_want.strip_prefix(&format!("{qty} ")).unwrap_or(&said_want).trim();
        let want = Some(said_want.to_string()).filter(|w| !w.is_empty()).unwrap_or_else(|| search.to_string());
        let words = |k: &str| -> Vec<String> { s[k].as_array().map(|a| a.iter().filter_map(Value::as_str).map(norm).filter(|w| !w.is_empty()).take(8).collect()).unwrap_or_default() };
        // A word the user said is never one to avoid.
        let said = padded(&format!("{heard} {want}"));
        let avoid = words("avoid").into_iter().filter(|w| !said.contains(&format!(" {w} "))).collect();
        let max_price = s["max_price"].as_f64().filter(|p| *p > 0.0);
        return Some(Step::Add(Want { search: search.into(), want, qty, must: words("must"), avoid, size: sizes(&text("size")).first().copied(), max_price }));
    }
    if s["cart"].as_bool() == Some(true) {
        return Some(Step::Cart);
    }
    if let Some(url) = s["open"].as_str() {
        return web(url).then(|| Step::Open(url.trim().into()));
    }
    if s["fill"].is_string() {
        return (!text("fill").is_empty() && !text("text").is_empty()).then(|| Step::Fill { field: text("fill"), text: text("text"), pick: text("pick") });
    }
    if let Some(label) = s["press"].as_str().map(str::trim).filter(|l| !l.is_empty()) {
        // A pay, order or request button is the user's to press.
        return Some(if hands_over(label) { Step::Stop(format!("Check and press “{label}” yourself.")) } else { Step::Press(label.into()) });
    }
    if let Some(what) = s["choose"].as_str().map(str::trim).filter(|w| !w.is_empty()) {
        return Some(Step::Choose(what.into()));
    }
    s["stop"].as_str().map(|say| Step::Stop(say.trim().into()))
}

/// The sizes `text` names: "500 ml", "1L", "1.5 ltr", "2 kg", "200 gm".
pub fn sizes(text: &str) -> Vec<Size> {
    let mut spaced = String::new();
    let mut last = ' ';
    for c in text.to_lowercase().chars() {
        if (last.is_ascii_digit() && c.is_alphabetic()) || (last.is_alphabetic() && c.is_ascii_digit()) {
            spaced.push(' ');
        }
        spaced.push(if c.is_alphanumeric() || c == '.' { c } else { ' ' });
        last = c;
    }
    let words: Vec<&str> = spaced.split_whitespace().map(|w| w.trim_matches('.')).collect();
    words.windows(2).filter_map(|w| {
        let n: f64 = w[0].parse().ok().filter(|n: &f64| *n > 0.0)?;
        let (k, unit) = match w[1] {
            "ml" => (1.0, "ml"),
            "l" | "lt" | "ltr" | "ltrs" | "litre" | "litres" | "liter" | "liters" => (1000.0, "ml"),
            "g" | "gm" | "gms" | "gr" | "gram" | "grams" => (1.0, "g"),
            "kg" | "kgs" | "kilo" | "kilos" | "kilogram" | "kilograms" => (1000.0, "g"),
            _ => return None,
        };
        Some(Size(n * k, unit))
    }).collect()
}

/// The price on a product's card: the first amount after "₹" (the selling price comes first).
pub fn price(card: &str) -> Option<f64> {
    let at = card.find('₹')? + '₹'.len_utf8();
    let digits: String = card[at..].trim_start().chars().take_while(|c| c.is_ascii_digit() || *c == ',' || *c == '.').filter(|c| *c != ',').collect();
    digits.trim_end_matches('.').parse().ok()
}

/// How a product's card fits the wanted item.
#[derive(Debug, PartialEq)]
pub enum Fit {
    /// Its words, size and price all fit.
    Yes,
    /// Nothing is wrong, but its size, price or pack is not clear from the card.
    Maybe,
    /// It is not the item: why.
    No(String),
}

/// "chips" finds "chip" too.
fn stem(word: &str) -> String {
    match word.strip_suffix('s') {
        Some(s) if word.len() > 3 && !s.ends_with('s') => s.to_string(),
        _ => word.to_string(),
    }
}

/// "Pack of 6", "6 x 250 ml", "combo": more than one of the item.
fn many(text: &str) -> bool {
    let t = padded(&text.replace('×', " x "));
    let words: Vec<&str> = t.split_whitespace().collect();
    let more = |w: &str| w.parse::<u32>().is_ok_and(|n| n > 1);
    t.contains(" pack of ") || t.contains(" combo") || t.contains(" set of ") || words.windows(2).any(|w| (w[1] == "x" && more(w[0])) || (w[0] == "x" && more(w[1])))
}

/// Each word of the phrase `w`, in any order ("amul taaza milk" is "Amul Taaza Toned Milk"), or the
/// phrase without spaces ("red bull" is "Redbull").
fn has(text: &str, compact: &str, w: &str) -> bool {
    let s = stem(w);
    s.split(' ').all(|part| text.contains(&format!(" {part}"))) || compact.contains(&s.replace(' ', ""))
}

/// A product with the plan's words for the item: the results for it are on the page, not the last
/// search's (owner 2026-12-19: butter was looked for among the chocolate).
pub fn named(want: &Want, card: &str) -> bool {
    let text = padded(card);
    let compact: String = text.chars().filter(|c| *c != ' ').collect();
    want.must.iter().all(|w| has(&text, &compact, w))
}

/// Whether the product on `card` is the wanted item: the plan's words, size and price.
pub fn fit(want: &Want, card: &str) -> Fit {
    let text = padded(card);
    let compact: String = text.chars().filter(|c| *c != ' ').collect();
    if let Some(w) = want.avoid.iter().find(|w| text.contains(&format!(" {w}"))) {
        return Fit::No(format!("it is “{w}”"));
    }
    if let Some(w) = want.must.iter().find(|w| !has(&text, &compact, w)) {
        return Fit::No(format!("it has no “{w}”"));
    }
    let mut sure = !many(card) || many(&want.want);
    if let Some(size) = want.size {
        let shown: Vec<Size> = sizes(card).into_iter().filter(|s| s.1 == size.1).collect();
        if !shown.is_empty() && !shown.iter().any(|s| (s.0 - size.0).abs() <= size.0 * 0.02) {
            return Fit::No("it is another size".into());
        }
        sure &= !shown.is_empty();
    }
    if let Some(max) = want.max_price {
        match price(card) {
            Some(p) if p > max + 0.5 => return Fit::No(format!("it costs ₹{p}")),
            Some(_) => {}
            None => sure = false,
        }
    }
    if sure { Fit::Yes } else { Fit::Maybe }
}

/// An add button: "ADD", "Add to cart" (not the "+" of a product in the cart).
fn is_add(name: &str) -> bool {
    let n = name.trim().to_lowercase();
    n == "add" || n.starts_with("add ") || ["add to cart", "add to bag", "add to basket", "add to trolley"].iter().any(|a| n.contains(a))
}

/// The "+" of a product in the cart; never an ADD, which could be another product's.
fn is_more(name: &str) -> bool {
    let n = name.trim().to_lowercase();
    n == "+" || n.starts_with("increase") || n.starts_with("increment") || n.contains("add one more")
}

fn quantity_control(name: &str) -> bool {
    let n = name.trim().to_lowercase();
    n.contains("increase quantity") || n.contains("decrease quantity") || n == "+" || n == "−" || n == "-"
}

fn long(e: &Element) -> bool {
    e.name.chars().count() > 12
}

fn area(r: (i32, i32, i32, i32)) -> i32 {
    (r.2 - r.0) * (r.3 - r.1)
}

fn center_in(inner: (i32, i32, i32, i32), outer: (i32, i32, i32, i32)) -> bool {
    let (x, y) = ((inner.0 + inner.2) / 2, (inner.1 + inner.3) / 2);
    (outer.0..=outer.2).contains(&x) && (outer.1..=outer.3).contains(&y)
}

/// The product's name on its card: the card's text without "ADD", prices, "OFF" and the like, its
/// first 24 characters (enough to find the card again after the page changed).
fn title(card: &str) -> String {
    let words: Vec<&str> = card.split_whitespace().collect();
    let start = words.iter().position(|w| {
        let l = w.to_lowercase();
        !(l == "add" || l == "off" || l.starts_with('₹') || l.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '%'))
    });
    let rest = start.map_or(String::new(), |s| words[s..].join(" "));
    rest.chars().take(24).collect::<String>().trim().to_lowercase()
}

/// The quantity on the card of a product in the cart: the number before its price, first ("1 ₹125
/// Red Bull …", Zepto), or after it, last ("… ₹29 2", Blinkit); never a number of the name
/// ("iPhone 16" was read as 16 in the cart, 2026-12-19).
fn count(card: &str) -> Option<u32> {
    let w: Vec<&str> = card.split_whitespace().collect();
    let number = |i: usize| w.get(i).and_then(|s| s.parse::<u32>().ok()).filter(|n| (1..=99).contains(n));
    let price = |i: usize| w.get(i).is_some_and(|s| s.starts_with('₹'));
    let last = w.len().saturating_sub(1);
    number(0).filter(|_| price(1)).or_else(|| number(last).filter(|_| last > 0 && price(last - 1)))
}

/// The text of the card around control `i`: the smallest long control it lies in, else the long
/// controls above it in its column, down from the add control above (another product's).
fn card_text(elements: &[Element], i: usize) -> String {
    let e = &elements[i];
    let around = (0..elements.len())
        .filter(|&j| j != i && long(&elements[j]) && !quantity_control(&elements[j].name) && center_in(e.rect, elements[j].rect))
        .min_by_key(|&j| area(elements[j].rect));
    if let Some(j) = around {
        return elements[j].name.clone();
    }
    let x = (e.rect.0 + e.rect.2) / 2;
    let column = |o: &Element| o.rect.0 <= x && x <= o.rect.2 && o.rect.3 <= e.rect.1 + 4;
    let top = elements[..i].iter().filter(|o| column(o) && (is_add(&o.name) || is_more(&o.name))).map(|o| o.rect.3).max().unwrap_or(e.rect.1 - 600);
    let parts: Vec<&str> = elements[..i].iter()
        .filter(|o| column(o) && o.rect.1 >= top && long(o) && !quantity_control(&o.name) && !matches!(o.role.as_str(), "Edit" | "ComboBox"))
        .map(|o| o.name.as_str()).collect();
    parts.join(" ").chars().take(200).collect()
}

/// A product on a results page.
#[derive(Debug, Clone, PartialEq)]
pub struct Product {
    /// The card's text: name, size, price.
    pub card: String,
    /// What adds one: its ADD, or the "+" of one in the cart already (index into the list).
    pub press: usize,
    /// Its name, to find the card again after the page changed ([`added`]).
    pub title: String,
    /// How many the cart holds, for a card that shows a quantity.
    pub count: Option<u32>,
}

/// The products a results page shows, in reading order, each with what adds one.
pub fn products(elements: &[Element]) -> Vec<Product> {
    let mut found: Vec<Product> = Vec::new();
    for (i, e) in elements.iter().enumerate() {
        let in_cart = !is_add(&e.name) && is_more(&e.name);
        if !is_add(&e.name) && !in_cart {
            continue;
        }
        // A whole card named "ADD …" whose own ADD is listed inside: that one is the product's.
        if long(e) && is_add(&e.name) && (0..elements.len()).any(|j| j != i && !long(&elements[j]) && is_add(&elements[j].name) && center_in(elements[j].rect, e.rect)) {
            continue;
        }
        let card = if long(e) && !in_cart { e.name.clone() } else { card_text(elements, i) };
        if card.is_empty() || found.iter().any(|p| p.card == card) {
            continue;
        }
        let count = in_cart.then(|| count(&card).unwrap_or(1));
        found.push(Product { title: title(&card), card, press: i, count });
    }
    // A card in the cart whose "+" is not listed (Blinkit's): as wide as the other cards, a count in
    // its text and no ADD. Its own press opens the product, so it is never pressed for one more.
    let widths: Vec<i32> = found.iter().filter_map(|p| elements.iter().find(|e| e.name == p.card)).map(|e| e.rect.2 - e.rect.0).collect();
    for (i, e) in elements.iter().enumerate() {
        let t = padded(&e.name);
        let wide = widths.iter().any(|w| (w - (e.rect.2 - e.rect.0)).abs() <= 8);
        if wide && long(e) && !quantity_control(&e.name) && !t.contains(" add ") && !t.contains(" notify ") && !found.iter().any(|p| p.card == e.name) {
            if let Some(n) = count(&e.name) {
                found.push(Product { title: title(&e.name), card: e.name.clone(), press: i, count: Some(n) });
            }
        }
    }
    found
}

/// The page's controls for a model, with their whole names (the page's own list cuts them at 60
/// characters: Uber's ride prices were cut off): `#N Role "name"`, N from 1.
pub fn list_text(elements: &[Element]) -> String {
    elements.iter().enumerate().map(|(i, e)| {
        let value = e.value.as_deref().filter(|v| !v.is_empty()).map_or(String::new(), |v| format!(" = \"{v}\""));
        let state = if e.selected { " [selected]" } else if e.focused { " [focused]" } else { "" };
        format!("#{} {} \"{}\"{value}{state}", i + 1, e.role, e.name)
    }).collect::<Vec<_>>().join("\n")
}

/// The products in a short list for a model: "#N card text", N from 1 as in `elements`.
pub fn listed(found: &[&Product]) -> String {
    found.iter().map(|p| format!("#{} {}{}", p.press + 1, p.card, p.count.map_or(String::new(), |n| format!(" (in the cart: {n})")))).collect::<Vec<_>>().join("\n")
}

/// Once the product named `title` is in the cart, its card shows a quantity ("−", "+"):
/// `Some(plus)`, with its "+" when listed, and the count it shows; `None` while it shows none.
pub fn added(elements: &[Element], title: &str) -> Option<(Option<usize>, Option<u32>)> {
    if title.is_empty() {
        return None;
    }
    let cards = elements.iter().filter(|c| long(c) && !quantity_control(&c.name) && c.name.to_lowercase().contains(title));
    cards.filter_map(|c| {
        let inside: Vec<usize> = (0..elements.len()).filter(|&j| quantity_control(&elements[j].name) && center_in(elements[j].rect, c.rect)).collect();
        (!inside.is_empty()).then(|| (c, inside.iter().copied().find(|&j| is_more(&elements[j].name))))
    }).min_by_key(|(c, _)| area(c.rect)).map(|(c, plus)| (plus, count(&c.name)))
}

/// The count on the card of the product named `title` once its ADD became a quantity: its text
/// holds no "ADD" then (Zepto "ADD ₹117 …" is "1 ₹117 …", Blinkit "… ₹80 ADD" is "… ₹80 1").
pub fn shows_count(elements: &[Element], title: &str) -> Option<u32> {
    if title.is_empty() {
        return None;
    }
    elements.iter()
        .filter(|c| long(c) && !quantity_control(&c.name) && c.name.to_lowercase().contains(title))
        .find(|c| !padded(&c.name).contains(" add ") && !padded(&c.name).contains(" notify "))
        // A card that never says "ADD" (Amazon's) shows no count: it is not "in the cart" by that.
        .and_then(|c| count(&c.name))
}

/// A control whose text starts with "ADD": a product card's button or the card itself. Its text can
/// hold an offer ("Buy 2 at ₹38"), which is no pay button.
pub fn starts_with_add(name: &str) -> bool {
    name.split(|c: char| !c.is_alphanumeric()).find(|w| !w.is_empty()).is_some_and(|w| w.eq_ignore_ascii_case("add"))
}

/// A whole product card named by its text ("ADD ₹125 Red Bull …"): pressing its middle opens the
/// product, so its own ADD button is pressed instead ([`target`]).
pub fn add_card(name: &str) -> bool {
    starts_with_add(name) && name.chars().count() > 12
}

/// What to press for a product card the goal model chose (index `i`): the ADD button inside it.
pub fn target(elements: &[Element], i: usize) -> usize {
    (0..elements.len())
        .filter(|&j| j != i && !long(&elements[j]) && is_add(&elements[j].name) && center_in(elements[j].rect, elements[i].rect))
        .min_by_key(|&j| area(elements[j].rect))
        .unwrap_or(i)
}

/// The products a results page shows, to tell a new page from the last one.
pub fn page_key(elements: &[Element]) -> String {
    products(elements).into_iter().map(|p| p.card).collect::<Vec<_>>().join("\n")
}

/// The page's cart button (never an "Add to cart").
pub fn cart(elements: &[Element]) -> Option<usize> {
    elements.iter().position(|e| {
        let n = e.name.trim().to_lowercase();
        !adds_to_cart(&n) && !is_add(&n) && (n == "cart" || n.starts_with("cart ") || n.contains("my cart") || n.contains("view cart") || n.contains("go to cart") || n.contains("items in cart"))
    })
}

/// The control the model named in `answer[field]` (from 1), when `fits` it, and never a pay button.
/// `Err` carries the model's reason for none.
pub fn chosen(answer: &Value, field: &str, elements: &[Element], fits: fn(&str) -> bool) -> Result<usize, String> {
    if let Some(why) = answer["none"].as_str() {
        return Err(why.to_string());
    }
    let n = answer[field].as_u64().ok_or("the model gave no control")? as usize;
    let e = elements.get(n.wrapping_sub(1)).ok_or("the model named a control that is not on the page")?;
    if !fits(&e.name) || (hands_over(&e.name) && !starts_with_add(&e.name)) {
        return Err(format!("the model named “{}”, which does not fit", e.name.chars().take(40).collect::<String>()));
    }
    Ok(n - 1)
}

/// An add button or the "+" of a product in the cart ([`PICK`]).
pub fn adds(name: &str) -> bool {
    is_add(name) || is_more(name)
}

/// The "+" of a product just added ([`PLUS`]).
pub fn more(name: &str) -> bool {
    is_more(name)
}

/// Anything but a field ([`CHOOSE`]).
pub fn any(_: &str) -> bool {
    true
}

/// "pickup" for "Pickup location", "From"; "dropoff" for "Drop", "Destination", "To".
fn meaning(w: &str) -> &str {
    if w.starts_with("pick") || ["from", "origin", "source", "start", "leaving"].contains(&w) {
        "pickup"
    } else if w.starts_with("drop") || ["destination", "to", "going"].contains(&w) {
        "dropoff"
    } else if w == "find" {
        "search"
    } else {
        w
    }
}

/// How well control `name` matches `label`: the share of the label's words in it (or a word of the
/// same meaning), 0 to 1.
pub fn score(label: &str, name: &str) -> f32 {
    let name = norm(name);
    let have: Vec<&str> = name.split(' ').filter(|w| !w.is_empty()).map(meaning).collect();
    let label = norm(label);
    let words: Vec<String> = label.split(' ').filter(|w| !w.is_empty()).map(|w| meaning(&stem(w)).to_string()).collect();
    if words.is_empty() || have.is_empty() {
        return 0.0;
    }
    words.iter().filter(|w| have.iter().any(|h| h.starts_with(w.as_str()))).count() as f32 / words.len() as f32
}

/// A page that asks to sign in first: its sign-in control (Swiggy sends Instamart there).
pub fn sign_in(elements: &[Element]) -> Option<usize> {
    elements.iter().position(|e| matches!(norm(&e.name).as_str(), "sign in" | "log in" | "login" | "signin" | "sign in or sign up" | "login or signup" | "login signup"))
}

/// A text field.
pub fn field(e: &Element) -> bool {
    matches!(e.role.as_str(), "Edit" | "ComboBox")
}

/// A control to press.
pub fn control(e: &Element) -> bool {
    !field(e) && !matches!(e.role.as_str(), "Text" | "Document")
}

/// The control (`kind`) whose name best matches `label`, when half its words or more are in it; the
/// shorter name on a tie; never a pay, order or request button.
pub fn best(elements: &[Element], label: &str, kind: fn(&Element) -> bool) -> Option<usize> {
    elements.iter().enumerate()
        .filter(|(_, e)| kind(e) && !hands_over(&e.name))
        .map(|(i, e)| (i, score(label, &e.name)))
        .filter(|(_, s)| *s >= 0.5)
        .max_by(|a, b| a.1.total_cmp(&b.1).then(elements[b.0].name.len().cmp(&elements[a.0].name.len())))
        .map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(name: &str, rect: (i32, i32, i32, i32)) -> Element {
        Element { name: name.into(), role: "Button".into(), rect, ..Default::default() }
    }

    fn el(name: &str) -> Element {
        at(name, (0, 0, 0, 0))
    }

    fn want(must: &[&str], avoid: &[&str], size: &str, max_price: f64) -> Want {
        Want { search: "x".into(), want: "x".into(), qty: 1, must: must.iter().map(|w| w.to_string()).collect(), avoid: avoid.iter().map(|w| w.to_string()).collect(), size: sizes(size).first().copied(), max_price: (max_price > 0.0).then_some(max_price) }
    }

    #[test]
    fn the_models_plan_is_read_and_checked() {
        let said = "two Dairy Milk for ₹20 and 1 L milk on Zepto, sugar free is fine";
        let answer = json!({"site": "zepto", "home": "https://www.zepto.com", "steps": [
            {"add": "dairy milk chocolate", "want": "2 Dairy Milk for ₹20", "qty": 2, "must": ["Dairy Milk"], "avoid": ["silk", "sugar free"], "size": "", "max_price": 20},
            {"add": "milk", "want": "1 L milk", "qty": 1, "must": ["milk"], "avoid": ["milkshake"], "size": "1 l", "max_price": 0},
            {"cart": true}, {"press": "Place order"}, {"stop": "Check the cart and pay."}]});
        let p = plan(&answer, said).expect("plan");
        assert_eq!((p.site.as_str(), p.home.as_str(), p.steps.len()), ("zepto", "https://www.zepto.com", 5));
        let Step::Add(first) = &p.steps[0] else { panic!("add") };
        assert_eq!(first.want, "Dairy Milk for ₹20", "the count is not in the words");
        assert_eq!((first.qty, first.must.clone(), first.avoid.clone(), first.max_price), (2, vec!["dairy milk".to_string()], vec!["silk".to_string()], Some(20.0)), "a word the user said is not avoided");
        let Step::Add(milk) = &p.steps[1] else { panic!("add") };
        assert_eq!(milk.size, Some(Size(1000.0, "ml")));
        assert_eq!(p.steps[3], Step::Stop("Check and press “Place order” yourself.".into()), "a pay button is the user's");
        assert_eq!(p.steps[2].said(), "open the cart");
        let uber = json!({"site": "uber", "home": "https://m.uber.com", "steps": [{"fill": "pickup", "text": "Mysore Palace", "pick": "Mysore Palace"}, {"press": "See prices"}, {"choose": "the cheapest ride"}, {"stop": "Press Request."}]});
        let p = plan(&uber, "book an uber from mysore palace").expect("uber");
        assert_eq!((p.site.as_str(), p.steps[1].clone()), ("uber", Step::Press("See prices".into())));
        let other = json!({"site": "makemytrip", "home": "https://www.makemytrip.com/flights", "steps": [{"fill": "From", "text": "Delhi", "pick": ""}]});
        assert_eq!(plan(&other, "book a flight").expect("any site").site, "makemytrip");
        let amazon = json!({"site": "amazon", "home": "https://www.amazon.in", "steps": [{"cart": true}]});
        assert_eq!(plan(&amazon, "Order Raspberry Pi from Robu.in.").expect("robu").home, "https://robu.in", "the shop the user said, not the model's");
        let p = plan(&amazon, "order a mug from chumbak.com").expect("any address");
        assert_eq!((p.site.as_str(), p.home.as_str(), p.known.is_none()), ("chumbak", "https://chumbak.com", true));
        assert_eq!(plan(&amazon, "order 2.5 kg of rice, e.g. basmati").expect("no address").site, "amazon");
        assert!(plan(&json!({"steps": []}), said).is_none());
        assert!(plan(&json!({"site": "zepto", "steps": [{"jump": 1}]}), said).is_none(), "an unknown step");
        assert!(plan(&json!({"site": "nowhere", "home": "file:///c:/x", "steps": [{"cart": true}]}), "order milk").is_none());
    }

    #[test]
    fn sizes_prices_and_words_decide_the_fit() {
        assert_eq!(sizes("Amul Taaza 1L, 2 x 500ml, 1.5 ltr, 200 gm, Size L"), vec![Size(1000.0, "ml"), Size(500.0, "ml"), Size(1500.0, "ml"), Size(200.0, "g")]);
        assert_eq!(price("ADD ₹1,299 ₹1,499 10% OFF"), Some(1299.0));
        assert_eq!(price("no price"), None);
        let milk = want(&["milk"], &["milkshake", "curd"], "1 l", 0.0);
        assert_eq!(fit(&milk, "ADD ₹56 Amul Taaza Toned Milk 1 L"), Fit::Yes);
        assert_eq!(fit(&milk, "ADD ₹28 Nandini Toned Milk 500 ml"), Fit::No("it is another size".into()));
        assert!(matches!(fit(&milk, "ADD ₹40 Amul Kool Milkshake 200 ml"), Fit::No(_)));
        assert_eq!(fit(&milk, "ADD ₹56 Heritage Milk"), Fit::Maybe, "no size on the card");
        assert_eq!(fit(&milk, "ADD ₹330 Amul Taaza Milk 1 L Pack of 6"), Fit::Maybe, "a pack of many");
        let bull = want(&["red bulls"], &[], "", 130.0);
        assert_eq!(fit(&bull, "ADD ₹125 Redbull Energy Drink 250 ml"), Fit::Yes, "a plural, and no space");
        assert_eq!(fit(&want(&["amul taaza milk"], &[], "", 0.0), "ADD ₹29 Amul Taaza Toned Fresh Milk"), Fit::Yes, "the words of a phrase apart");
        assert_eq!(fit(&bull, "ADD ₹160 Red Bull Energy Drink 350 ml"), Fit::No("it costs ₹160".into()));
        assert!(matches!(fit(&bull, "ADD ₹99 Monster Energy"), Fit::No(_)));
    }

    #[test]
    fn products_are_found_with_their_cards_and_counts() {
        let page = [at("Search for products", (0, 0, 400, 40)), at("ADD ₹88 ₹95 ₹7 OFF Milky Mist Toned Milk 1 ltr 4.7 (509)", (0, 100, 200, 400)), at("ADD", (20, 350, 80, 380)),
            at("ADD ₹28 Nandini Toned Milk 500 ml", (220, 100, 420, 400)), at("1 ₹125 Red Bull Energy Drink | Ready To", (440, 100, 640, 400)), at("Decrease quantity by one", (450, 350, 480, 380)), at("Increase quantity by one", (600, 350, 630, 380))];
        let found = products(&page);
        assert_eq!(found.iter().map(|p| (p.press, p.count)).collect::<Vec<_>>(), vec![(2, None), (3, None), (6, Some(1))]);
        assert_eq!(found[0].title, "milky mist toned milk 1");
        assert_eq!(found[2].card, "1 ₹125 Red Bull Energy Drink | Ready To");
        assert_eq!(target(&page, 1), 2);
        assert_eq!(added(&page, "red bull energy drink | r"), Some((Some(6), Some(1))));
        assert_eq!(added(&page, "milky mist toned milk 1"), None);
        assert_eq!(count("8 mins Amul Taaza Toned Milk 500 ml ₹29 2"), Some(2));
        assert_eq!(count("ADD ₹20 Sting 250 ml Buy 2 at ₹38"), None);
        assert_eq!(count("1 ₹125 Red Bull Energy Drink | Ready To"), Some(1));
        assert_eq!(count("Apple iPhone 16 (128 GB) - Black ₹79,900"), None, "a number of the name");
        assert_eq!(shows_count(&[at("Apple iPhone 16 (128 GB) - Black", (0, 0, 200, 300))], "apple iphone 16 (128 gb)"), None, "no ADD that became a count");
        let blinkit = [at("12 MINS Amul Taaza Homogenised Toned Milk 1 ltr ₹80 2", (0, 0, 200, 300)), at("12 MINS Amul Gold Milk 1 ltr ₹86 ADD", (220, 0, 420, 300))];
        assert_eq!(shows_count(&blinkit, "mins amul taaza homogeni"), Some(2));
        assert_eq!(shows_count(&blinkit, "mins amul gold milk 1 lt"), None, "still ADD");
        let grid = [blinkit[0].clone(), blinkit[1].clone(), at("ADD", (240, 250, 300, 280)), at("Showing results for amul milk 2", (0, 320, 600, 340))];
        let found = products(&grid);
        assert_eq!(found.iter().map(|p| (p.press, p.count)).collect::<Vec<_>>(), vec![(2, None), (0, Some(2))], "a card in the cart with no + listed");
        // A shop whose card is no one control: the text above the button in its column.
        let loose = [at("Amul Butter 100 g", (0, 100, 200, 130)), at("₹58 ₹60 (₹58/100 g)", (0, 140, 200, 160)), at("Add to cart", (0, 170, 100, 200)),
            at("Amul Cheese Slices 200 g", (0, 220, 200, 250)), at("Add to cart", (0, 290, 100, 320)), at("Go to cart", (500, 0, 600, 30))];
        let found = products(&loose);
        assert_eq!(found.iter().map(|p| p.card.as_str()).collect::<Vec<_>>(), vec!["Amul Butter 100 g ₹58 ₹60 (₹58/100 g)", "Amul Cheese Slices 200 g"]);
        assert_eq!(cart(&loose), Some(5));
    }

    #[test]
    fn the_models_answers_are_checked() {
        let page = [el("Search for products"), el("ADD ₹56 Amul Taaza Toned Milk 1 L"), el("Pay ₹56"), el("Cart"), el("Increase quantity by one")];
        assert_eq!(chosen(&json!({"add": 2}), "add", &page, adds), Ok(1));
        assert_eq!(chosen(&json!({"add": 5}), "add", &page, adds), Ok(4), "the + of one in the cart");
        assert!(chosen(&json!({"add": 3}), "add", &page, adds).is_err(), "never a pay button");
        assert!(chosen(&json!({"add": 1}), "add", &page, adds).is_err());
        assert!(chosen(&json!({"add": 9}), "add", &page, adds).is_err());
        assert_eq!(chosen(&json!({"none": "only chargers"}), "add", &page, adds), Err("only chargers".into()));
        let offer = [el("ADD ₹20 Sting Ready to Drink Beverage 250 ml Buy 2 at ₹38")];
        assert_eq!(chosen(&json!({"add": 1}), "add", &offer, adds), Ok(0), "an offer on the card is no pay button");
        assert!(add_card(&offer[0].name) && !add_card("ADD") && !add_card("Address book and more") && starts_with_add("ADD"));
        assert_eq!(cart(&page), Some(3));
    }

    #[test]
    fn fields_and_buttons_are_found_by_their_words() {
        let mut uber = vec![el("Where to?"), el("Pickup location"), el("Dropoff location"), el("See prices"), el("Request UberGo")];
        for e in &mut uber[..3] {
            e.role = "Edit".into();
        }
        assert_eq!(best(&uber, "pickup", field), Some(1));
        assert_eq!(best(&uber, "drop-off location", field), Some(2));
        assert_eq!(best(&uber, "See prices", control), Some(3));
        assert_eq!(best(&uber, "Request", control), None, "never a request button");
        assert_eq!(best(&uber, "From", field), Some(1));
        assert!(wanted("Add Red Bull to my Zepto cart") && wanted("Order two Red Bulls from Zetto") && !wanted("Open Zepto"));
        assert_eq!(site_in("order on big basket").map(|s| s.name), Some("bigbasket"));
        assert_eq!(query("milk 1 L"), "milk+1+L");
    }
}
