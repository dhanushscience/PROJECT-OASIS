//! A fast errand on a website (owner 2026-12-19): one call to a fast model gives the plan
//! ([`crate::errand::PLAN`]); OASIS does each step on the page the OASIS Bridge reads, by the
//! controls' text; a model chooses only when the words do not settle it (the local D1 first, then
//! the fast model); the goal model takes over what is left when a step fails. The user only pays.
//! Pure part: [`crate::errand`].

use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

use oasis_core::voice::planner::{hands_over, is_claude, json_object};
use oasis_core::voice::screen::Element;
use serde_json::{json, Value};

use crate::errand::{added, list_text, shows_count, sign_in, any, best, cart, chosen, control, field, fit, listed, more, named, page_key, plan, products, query, score, Fit, Plan, Product, Step, Want, CHOOSE, PICK, PLAN, PLUS};

/// Opens a link in the browser (a new tab of the one in front).
pub type Open = Box<dyn Fn(String) + Send>;
/// Hands a goal to the goal model; `false` when it could not start.
pub type Fallback = Box<dyn FnOnce(String) -> bool + Send>;

/// The model that makes the plan and the choices: Groq's small fast one when there is a Groq key,
/// else the goal model (owner 2026-12-19: "even for Gemini it should work").
pub struct Chooser {
    /// The service's address, without `/chat/completions`.
    pub base: String,
    pub model: String,
    pub key: Option<String>,
    /// Groq's model reasons briefly; other services keep their own default.
    pub quick: bool,
    /// Used when this one's limit is reached for a while (Groq's free plan: 100 requests a day).
    pub backup: Option<Box<Chooser>>,
}

impl Chooser {
    pub fn groq(key: String, backup: Chooser) -> Chooser {
        Chooser { base: "https://api.groq.com/openai/v1".into(), model: crate::errand::MODEL.into(), key: Some(key), quick: true, backup: Some(Box::new(backup)) }
    }
}

/// Do the errand `heard` on a thread of its own; returns the task's id at once.
pub fn errand(log: PathBuf, heard: String, chooser: Chooser, open: Open, fallback: Fallback, done: super::MessageDone) -> u64 {
    let said = heard.clone();
    super::task(log, heard, "errand", "errand", chooser.model.clone(), Box::new(move |steps| run(&said, &chooser, &open, fallback, steps).map(|did| (did, None))), done)
}

/// One answer from the model: its JSON, and how long it took.
fn choose(chooser: &Chooser, system: &str, user: &str) -> Result<(Value, u128), String> {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    let agent = AGENT.get_or_init(|| ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).http_status_as_error(false).build().into());
    let mut body = json!({"model": chooser.model, "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}]});
    if !is_claude(&chooser.model) {
        body["temperature"] = json!(0);
        body["response_format"] = json!({"type": "json_object"});
    }
    if chooser.quick {
        body["reasoning_effort"] = json!("low");
    }
    let started = Instant::now();
    let url = format!("{}/chat/completions", chooser.base.trim_end_matches('/'));
    let send = || {
        let request = agent.post(&url).header("Content-Type", "application/json");
        let request = match &chooser.key {
            Some(key) => request.header("Authorization", &format!("Bearer {key}")),
            None => request,
        };
        request.send(body.to_string()).map_err(|e| format!("could not reach the model: {e}"))
    };
    let mut response = send()?;
    // The free plan's per-minute limit: try again after the time the service asks (at most 5 s).
    for _ in 0..2 {
        if response.status() != 429 {
            break;
        }
        let asked = response.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(1.5);
        if let Some(backup) = chooser.backup.as_deref().filter(|_| asked > 5.0) {
            return choose(backup, system, user);
        }
        sleep(Duration::from_secs_f64(asked.clamp(0.5, 5.0)));
        super::alive()?;
        response = send()?;
    }
    let status = response.status();
    if let Some(backup) = chooser.backup.as_deref().filter(|_| status.is_server_error() || status == 429) {
        return choose(backup, system, user);
    }
    let text = response.body_mut().read_to_string().map_err(|e| format!("the model's answer could not be read: {e}"))?;
    if !status.is_success() {
        return Err(format!("the model answered {status}"));
    }
    let reply: Value = serde_json::from_str(&text).map_err(|_| "the model's answer is not JSON".to_string())?;
    let content = reply["choices"][0]["message"]["content"].as_str().unwrap_or("");
    let answer = serde_json::from_str(json_object(content)).map_err(|_| "the model's answer is not JSON".to_string())?;
    Ok((answer, started.elapsed().as_millis()))
}

/// Press control `i` (from 0) of the newest list.
fn press(i: usize) -> Result<(), String> {
    super::alive()?;
    super::page::press(i + 1).unwrap_or_else(|| Err("the page was not read from the browser".into())).map(|_| ())
}

fn names(els: &[Element]) -> Vec<String> {
    els.iter().map(|e| e.name.clone()).collect()
}

/// The control below the field (at `top`) whose text best matches the suggestion to pick (or the
/// text typed); a new one before one that was there (a recent place), the first on a tie.
fn suggestion(els: &[Element], top: i32, before: &[String], pick: &str, typed: &str) -> Option<usize> {
    els.iter().enumerate().rev()
        .filter(|(_, e)| control(e) && e.rect.1 >= top && !hands_over(&e.name))
        .map(|(i, e)| (i, score(pick, &e.name).max(score(typed, &e.name) * 0.9) + if before.contains(&e.name) { 0.0 } else { 0.01 }))
        .filter(|(_, s)| *s >= 0.5)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

struct Errand<'a> {
    plan: &'a Plan,
    chooser: &'a Chooser,
    open: &'a Open,
    /// The site is open in a tab of its own.
    opened: bool,
    started: Instant,
    steps: &'a mut Vec<String>,
    /// What is done, for the note and the goal model.
    done: Vec<String>,
    /// Items the site does not show: skipped and told (owner 2026-12-19: the goal model looked for
    /// a size Blinkit does not sell for 110 s).
    missing: Vec<String>,
    /// The errand ends here with this for the user (the site asks to sign in).
    end: Option<String>,
}

impl Errand<'_> {
    fn note(&mut self, what: String) {
        let ms = self.started.elapsed().as_millis();
        self.steps.push(format!("{what} at {ms} ms"));
    }

    /// The site's tab in front, read through the Bridge; `None` when another window is in front.
    fn page(&self) -> Option<(String, Vec<Element>)> {
        let title = oasis_win::window::foreground_window().map(oasis_win::window::window_title)?;
        if !title.to_lowercase().contains(&self.plan.site) {
            return None;
        }
        super::page::screen(&title)
    }

    /// Read until `ready` holds for the page, up to `ms`; `None` when it never did.
    fn wait(&self, ms: u64, ready: impl Fn(&[Element]) -> bool) -> Result<Option<(String, Vec<Element>)>, String> {
        let waited = Instant::now();
        loop {
            super::alive()?;
            if let Some((text, els)) = self.page().filter(|(_, els)| ready(els)) {
                return Ok(Some((text, els)));
            }
            if waited.elapsed() > Duration::from_millis(ms) {
                return Ok(None);
            }
            sleep(Duration::from_millis(100));
        }
    }

    /// Open `url`: in the site's tab when it is in front, else the first time in a new tab, then in
    /// the same tab (Ctrl+L, the link, Enter).
    fn go(&mut self, url: &str) -> Result<(), String> {
        self.opened |= self.page().is_some();
        if !self.opened {
            (self.open)(url.to_string());
            self.opened = true;
        } else {
            if self.page().is_none() {
                return Err(format!("{} is no longer in front", self.plan.site));
            }
            super::tap(0x4C, true)?;
            sleep(Duration::from_millis(120));
            oasis_win::input::send_text(url).map_err(|e| format!("Windows refused the keys: {e:?}"))?;
            super::tap(0x0D, false)?;
        }
        self.note(format!("opened {url}"));
        Ok(())
    }

    /// The page asks to sign in: the errand ends with that for the user.
    fn signed_out(&mut self) -> bool {
        let asks = self.page().is_some_and(|(_, els)| sign_in(&els).is_some());
        if asks {
            self.end = Some(format!("Sign in to {} in the browser, then say it again.", self.plan.site));
        }
        asks
    }

    /// The site's home, once.
    fn home(&mut self) -> Result<(), String> {
        if !self.opened {
            self.go(&self.plan.home.clone())?;
        }
        Ok(())
    }

    /// One control from the fast model: the one it named in `field` that `fits`; `None` when it
    /// said none fits.
    fn ask(&mut self, system: &str, user: &str, els: &[Element], field: &str, fits: fn(&str) -> bool) -> Result<Option<usize>, String> {
        let (answer, ms) = choose(self.chooser, system, user)?;
        self.note(format!("model in {ms} ms: {answer}"));
        if answer["none"].is_string() {
            return Ok(None);
        }
        chosen(&answer, field, els, fits).map(Some)
    }

    /// The local D1 picks among products that all fit (owner: "for slight confusion, the D1 model,
    /// very fast"); `None` when it is not running or not sure.
    fn d1(&mut self, w: &Want, found: &[&Product]) -> Option<usize> {
        let base = super::use_base()?;
        let mut criteria = serde_json::Map::new();
        for (k, p) in found.iter().enumerate().take(8) {
            criteria.insert(format!("p{}", k + 1), json!(p.card));
        }
        criteria.insert("none".into(), json!("none of these is the wanted item"));
        let t = Instant::now();
        let got = super::ask_choice(&base, &format!("Wanted item: {}", w.want), "Pick the product that is the wanted item in kind, size, flavour and price. A pack of many is not one item.", criteria);
        self.note(format!("D1 in {} ms: {got:?}", t.elapsed().as_millis()));
        let (key, sure) = got.ok()?;
        let n: usize = key.strip_prefix('p')?.parse().ok()?;
        (sure >= 0.6 && (1..=found.len().min(8)).contains(&n)).then(|| n - 1)
    }

    /// The product to add: the only one whose words, size and price fit; with more, D1 picks (else
    /// the first); with none sure, the fast model reads them, or the whole page. `None`: the item is
    /// not on the page.
    fn pick(&mut self, w: &Want, els: &[Element], found: &[Product]) -> Result<Option<Product>, String> {
        let fits: Vec<(&Product, Fit)> = found.iter().take(12).map(|p| (p, fit(w, &p.card))).collect();
        let yes: Vec<&Product> = fits.iter().filter(|(_, f)| *f == Fit::Yes).map(|(p, _)| *p).collect();
        let maybe: Vec<&Product> = fits.iter().filter(|(_, f)| *f == Fit::Maybe).map(|(p, _)| *p).collect();
        self.note(format!("{} fit, {} maybe, of {}", yes.len(), maybe.len(), fits.len()));
        if yes.len() == 1 {
            self.note(format!("only “{}” fits", yes[0].title));
            return Ok(Some(yes[0].clone()));
        }
        // Several fit: D1 chooses; else the first, as the fast model did (2026-12-19, Zepto: it took
        // the first that fit both times), with no cloud call (Groq's free plan: 100 a day).
        if yes.len() > 1 {
            let k = self.d1(w, &yes).unwrap_or(0);
            self.note(format!("took “{}”", yes[k].title));
            return Ok(Some(yes[k].clone()));
        }
        let some = if yes.is_empty() { maybe } else { yes };
        if !some.is_empty() {
            let Some(i) = self.ask(PICK, &format!("Wanted item: {}\n{}", w.want, listed(&some)), els, "add", any)? else { return Ok(None) };
            return some.iter().find(|p| p.press == i || els[i].name == p.card).map(|p| Some((*p).clone())).ok_or_else(|| "the model named another control".into());
        }
        // Nothing fits the plan's words (a wrong word to avoid): the model reads the page, and its
        // product must still have the item's words, size and price (owner: never a wrong item).
        let Some(i) = self.ask(PICK, &format!("Wanted item: {}\n{}", w.want, list_text(els)), els, "add", any)? else { return Ok(None) };
        let p = found.iter().find(|p| p.press == i || els[i].name == p.card).ok_or("the model named no product with an ADD on the page")?;
        match fit(&Want { avoid: Vec::new(), ..w.clone() }, &p.card) {
            Fit::No(why) => {
                self.note(format!("the model named “{}”, but {why}", p.title));
                Ok(None)
            }
            _ => Ok(Some(p.clone())),
        }
    }

    fn add(&mut self, w: &Want) -> Result<(), String> {
        let old = self.page().map(|(_, els)| page_key(&els));
        match self.plan.known.filter(|s| !s.search.is_empty()) {
            Some(site) => self.go(&format!("{}{}", site.search, query(&w.search)))?,
            None => self.search(&w.search)?,
        }
        // The new results: other products than before, one of them with the item's words; after 3 s
        // any products (the words can be spelt another way).
        let t = Instant::now();
        let Some((_, els)) = self.wait(8000, |els| {
            let found = products(els);
            (found.is_empty() && sign_in(els).is_some() && t.elapsed() > Duration::from_secs(2))
                || (!found.is_empty() && ((old.as_deref() != Some(page_key(els).as_str()) && found.iter().any(|p| named(w, &p.card))) || t.elapsed() > Duration::from_secs(3)))
        })?
        else {
            return Err("the page showed no products (is the OASIS Bridge on?)".into());
        };
        // Only the user signs in: the goal model would stop there too.
        if products(&els).is_empty() {
            self.end = Some(format!("Sign in to {} in the browser, then say the order again.", self.plan.site));
            return Ok(());
        }
        let mut found = products(&els);
        let mut els = els;
        // Nothing on the first screen fits: the next may hold it (Blinkit lists a card's ADD only
        // once it is on screen).
        if !found.iter().take(12).any(|p| !matches!(fit(w, &p.card), Fit::No(_))) && super::page::scroll(false) {
            sleep(Duration::from_millis(400));
            if let Some((_, e)) = self.page().filter(|(_, e)| !products(e).is_empty()) {
                found = products(&e);
                els = e;
                self.note("scrolled for more".into());
            }
        }
        self.note(format!("{} products for “{}”", found.len(), w.search));
        #[cfg(feature = "dev-say")]
        crate::dev_say::keep(&format!("{}-{}", self.done.len() + 1, w.search), &list_text(&els));
        let Some(p) = self.pick(w, &els, &found)? else {
            self.note(format!("“{}” is not on the page: skipped", w.want));
            self.missing.push(format!("{} (not on the page)", w.shown()));
            return Ok(());
        };
        let have = match p.count {
            Some(n) => {
                self.note(format!("“{}” is in the cart ×{n}", p.title));
                n
            }
            None => {
                let mark = cart(&els).map(|i| els[i].name.clone());
                press(p.press)?;
                self.note(format!("pressed ADD of “{}”", p.title));
                // In the cart once its card shows a quantity, or the cart button changed.
                let shown = self.wait(2500, |els| added(els, &p.title).is_some() || shows_count(els, &p.title).is_some() || cart(els).map(|i| els[i].name.clone()) != mark)?;
                #[cfg(feature = "dev-say")]
                if shown.is_none() {
                    crate::dev_say::keep(&format!("{}-{}-not-added", self.done.len() + 1, w.search), &self.page().map(|(t, _)| t).unwrap_or_default());
                }
                let (_text, els) = shown.ok_or_else(|| format!("“{}” did not show in the cart after ADD (a size to choose?)", w.want))?;
                #[cfg(feature = "dev-say")]
                crate::dev_say::keep(&format!("{}-{}-added", self.done.len() + 1, w.search), &_text);
                let have = added(&els, &p.title).and_then(|a| a.1).or_else(|| shows_count(&els, &p.title)).unwrap_or(1);
                self.note(format!("in the cart ×{have}"));
                have
            }
        };
        let have = self.up_to(w, &p.title, have)?;
        self.note(format!("“{}” ×{have} in the cart", p.title));
        self.done.push(w.shown());
        Ok(())
    }

    /// Press the product's "+" until the cart holds `qty` (never "−": what the cart held stays);
    /// the count it holds then.
    fn up_to(&mut self, w: &Want, title: &str, mut have: u32) -> Result<u32, String> {
        for _ in 0..w.qty + 2 {
            if have >= w.qty {
                return Ok(have);
            }
            let (_, els) = self.page().ok_or("the page could not be read")?;
            let (plus, shown) = added(&els, title).unwrap_or((None, shows_count(&els, title)));
            have = shown.unwrap_or(have);
            if have >= w.qty {
                return Ok(have);
            }
            let p = match plus {
                Some(p) => Some(p),
                None if els.iter().any(|e| more(&e.name)) => self.ask(PLUS, &format!("Product added: {}\n{}", w.want, list_text(&els)), &els, "press", more).ok().flatten(),
                None => None,
            };
            // No "+" listed (Blinkit's are not controls): the goal model could not press one either.
            let Some(p) = p else {
                super::alive()?;
                self.missing.push(format!("{} (×{have} in the cart, no “+” to press)", w.shown()));
                return Ok(have);
            };
            press(p)?;
            match shown {
                // The card shows its count: wait for it to go up.
                Some(n) => {
                    self.wait(1500, |els| added(els, title).and_then(|a| a.1).or_else(|| shows_count(els, title)).is_some_and(|m| m > n))?.ok_or("the count did not go up")?;
                }
                None => {
                    sleep(Duration::from_millis(350));
                    have += 1;
                }
            }
        }
        Err(format!("“{}” did not reach ×{}", w.want, w.qty))
    }

    /// On a site OASIS has no search link for: its search box, then Enter.
    fn search(&mut self, words: &str) -> Result<(), String> {
        self.home()?;
        let (_, els) = self.wait(8000, |els| best(els, "search", field).is_some() || best(els, "search", control).is_some())?.ok_or("no search box on the page")?;
        let n = match best(&els, "search", field) {
            Some(n) => n,
            None => {
                press(best(&els, "search", control).ok_or("no search box")?)?;
                let (_, els) = self.wait(3000, |els| best(els, "search", field).is_some())?.ok_or("no search box")?;
                best(&els, "search", field).ok_or("no search box")?
            }
        };
        match super::page::type_text(Some(n + 1), words, false, true) {
            Some(done) if !done.starts_with("Error") => Ok(()),
            other => Err(other.unwrap_or_else(|| "the search box could not be typed in".into())),
        }
    }

    fn fill(&mut self, label: &str, text: &str, pick: &str) -> Result<(), String> {
        self.home()?;
        // A field named so first ("Pickup now" is a button that also says pickup); then any field;
        // a button that opens the field only when no field shows.
        let t = Instant::now();
        let after = |s: u64| t.elapsed() > Duration::from_millis(s);
        let Some((_, els)) = self.wait(8000, |els| best(els, label, field).is_some() || (after(1500) && els.iter().any(field)) || (after(4000) && best(els, label, control).is_some()))? else {
            return if self.signed_out() { Ok(()) } else { Err(format!("no “{label}” on the page")) };
        };
        #[cfg(feature = "dev-say")]
        crate::dev_say::keep(&format!("fill-{label}"), &list_text(&els));
        let (n, els) = match best(&els, label, field) {
            Some(n) => (n, els),
            // The fields' names do not tell (Uber's are both "Search for a location"): the fast model
            // reads the page.
            None if els.iter().any(field) => {
                let i = self.ask(CHOOSE, &format!("The user wants to type “{text}” in the {label} field. Name that text field.\n{}", list_text(&els)), &els, "press", any)?.ok_or_else(|| format!("no “{label}” field"))?;
                if !field(&els[i]) {
                    return Err(format!("the model named “{}”, which is no text field", els[i].name));
                }
                (i, els)
            }
            None => {
                // A button that opens the field ("Where to?").
                press(best(&els, label, control).ok_or("no field")?)?;
                let (_, els) = self.wait(3000, |els| best(els, label, field).is_some() || els.iter().any(|e| field(e) && e.focused))?.ok_or_else(|| format!("no “{label}” field"))?;
                (best(&els, label, field).or_else(|| els.iter().position(|e| field(e) && e.focused)).ok_or("no field")?, els)
            }
        };
        let before = names(&els);
        // Real keys: a script's text is not taken by every form (Uber's field stayed empty).
        press(n)?;
        sleep(Duration::from_millis(150));
        super::tap(0x41, true)?;
        oasis_win::input::send_text(text).map_err(|e| format!("Windows refused the keys: {e:?}"))?;
        if pick.is_empty() {
            super::tap(0x0D, false)?;
        }
        self.note(format!("typed “{text}” in “{}”", els[n].name));
        if pick.is_empty() {
            return Ok(());
        }
        let top = els[n].rect.1;
        let shown = self.wait(5000, |els| suggestion(els, top, &before, pick, text).is_some())?;
        #[cfg(feature = "dev-say")]
        if shown.is_none() {
            let page = self.page().map(|(t, els)| format!("field top {top}\n{t}\n{:?}", els.iter().map(|e| (&e.role, e.rect)).collect::<Vec<_>>())).unwrap_or_default();
            crate::dev_say::keep(&format!("suggest-{label}"), &page);
        }
        let (_, els) = shown.ok_or_else(|| format!("no suggestion “{pick}”"))?;
        let s = suggestion(&els, top, &before, pick, text).ok_or("no suggestion")?;
        press(s)?;
        self.note(format!("chose “{}”", els[s].name));
        Ok(())
    }

    /// Press the control named `label` (the fast model names it when no control has its words:
    /// "See prices" is "Search" on Uber), then wait (up to 3 s) for the page to change.
    fn press_named(&mut self, label: &str) -> Result<(), String> {
        self.home()?;
        let t = Instant::now();
        let Some((_, els)) = self.wait(8000, |els| best(els, label, control).is_some() || (t.elapsed() > Duration::from_millis(2000) && !els.is_empty()))? else {
            return if self.signed_out() { Ok(()) } else { Err(format!("no “{label}” on the page")) };
        };
        let i = match best(&els, label, control) {
            Some(i) => i,
            None => match self.ask(CHOOSE, &format!("The user wants to press “{label}”, or the control that does the same.\n{}", list_text(&els)), &els, "press", any)? {
                Some(i) => i,
                // The page went on by itself (Uber shows the rides once both places are in): the next
                // step reads the page anyway.
                None => {
                    self.note(format!("no “{label}” on the page: skipped"));
                    return Ok(());
                }
            },
        };
        let before = names(&els);
        press(i)?;
        self.note(format!("pressed “{}”", els[i].name));
        self.wait(3000, |els| names(els) != before)?;
        Ok(())
    }

    /// The page once its controls stop changing for 0.8 s and none says "Loading" (prices load
    /// late), at most `ms`.
    fn settled(&self, ms: u64) -> Result<(String, Vec<Element>), String> {
        let t = Instant::now();
        let mut last: Option<(Vec<String>, Instant)> = None;
        loop {
            super::alive()?;
            if let Some((text, els)) = self.page() {
                let now = names(&els);
                let loading = now.iter().any(|n| n.to_lowercase().contains("loading"));
                match &last {
                    Some((before, since)) if *before == now && !loading => {
                        if since.elapsed() >= Duration::from_millis(800) || t.elapsed() > Duration::from_millis(ms) {
                            return Ok((text, els));
                        }
                    }
                    _ if loading && t.elapsed() > Duration::from_millis(ms) => return Ok((text, els)),
                    _ => last = Some((now, Instant::now())),
                }
            } else if t.elapsed() > Duration::from_millis(ms) {
                return Err("the page could not be read".into());
            }
            sleep(Duration::from_millis(200));
        }
    }

    /// The fast model chooses on the settled page; when it sees no options, a question in the way
    /// (Uber asks for the airline) is skipped: three tries.
    fn choose_one(&mut self, what: &str) -> Result<(), String> {
        self.home()?;
        for _ in 0..3 {
            let (_, els) = self.settled(6000)?;
            #[cfg(feature = "dev-say")]
            crate::dev_say::keep("choose", &list_text(&els));
            let ask = format!("The user wants: {what}\n{}", list_text(&els));
            if let Some(i) = self.ask(CHOOSE, &ask, &els, "press", any)? {
                press(i)?;
                self.note(format!("chose “{}”", els[i].name));
                return Ok(());
            }
            let Some(k) = els.iter().position(|e| matches!(e.name.trim().to_lowercase().as_str(), "skip" | "not now" | "no thanks" | "maybe later" | "close" | "×")) else { break };
            press(k)?;
            self.note(format!("pressed “{}” to see the options", els[k].name));
        }
        Err(format!("nothing on the page for “{what}”"))
    }

    /// The cart: its button on the page, else the site's cart link.
    fn cart(&mut self) -> Result<(), String> {
        if let Some((_, els)) = self.page() {
            if let Some(i) = cart(&els) {
                press(i)?;
                self.note("cart opened".into());
                return Ok(());
            }
        }
        match self.plan.known.map(|s| s.cart).filter(|c| !c.is_empty()) {
            Some(url) => self.go(url),
            None => Err("no cart button on the page".into()),
        }
    }
}

fn run(heard: &str, chooser: &Chooser, open: &Open, fallback: Fallback, steps: &mut Vec<String>) -> Result<String, String> {
    let started = Instant::now();
    let planned = match choose(chooser, PLAN, heard) {
        Ok((answer, ms)) => {
            steps.push(format!("plan in {ms} ms: {answer}"));
            plan(&answer, heard)
        }
        Err(why) => {
            steps.push(why);
            None
        }
    };
    let Some(planned) = planned else {
        steps.push("to the goal model: no plan".into());
        return if fallback(heard.to_string()) { Ok("The goal model does this.".into()) } else { Err("no plan for this".into()) };
    };
    let mut e = Errand { plan: &planned, chooser, open, opened: false, started, steps, done: Vec::new(), missing: Vec::new(), end: None };
    let mut last = String::new();
    for (k, step) in planned.steps.iter().enumerate() {
        let result = match step {
            Step::Add(w) => e.add(w),
            // The items are in: a missing cart button only leaves the cart to the user.
            Step::Cart => {
                if let Err(why) = e.cart() {
                    e.note(why);
                }
                Ok(())
            }
            Step::Open(url) => e.go(url),
            Step::Fill { field, text, pick } => e.fill(field, text, pick),
            Step::Press(label) => e.press_named(label),
            Step::Choose(what) => e.choose_one(what),
            Step::Stop(say) => {
                last = say.clone();
                break;
            }
        };
        if let Some(say) = e.end.take() {
            last = say;
            break;
        }
        if let Err(why) = result {
            super::alive()?;
            let done = std::mem::take(&mut e.done);
            return hand_over(fallback, &planned, k, &done, &why, e.steps);
        }
    }
    let mut did = if e.done.is_empty() { String::new() } else { format!("Added to your {} cart: {}. ", planned.site, e.done.join(", ")) };
    if !e.missing.is_empty() {
        did.push_str(&format!("Not done on {}: {}. ", planned.site, e.missing.join(", ")));
    }
    Ok(format!("{did}{}", if last.is_empty() { "Done." } else { &last }).trim().to_string())
}

/// Give the steps from `k` on to the goal model, the site already open.
fn hand_over(fallback: Fallback, plan: &Plan, k: usize, done: &[String], why: &str, steps: &mut Vec<String>) -> Result<String, String> {
    let left: Vec<String> = plan.steps[k..].iter().map(Step::said).collect();
    // The address too: told only "amazon", the goal model opened amazon.com, not amazon.in.
    let mut goal = format!("On {} ({}, open in the browser): {}.", plan.site, plan.home, left.join("; "));
    if !done.is_empty() {
        goal.push_str(&format!(" Done already, do not do again: {}.", done.join(", ")));
    }
    steps.push(format!("to the goal model: {why}"));
    if fallback(goal) {
        Ok(format!("{why}; the goal model goes on."))
    } else {
        Err(format!("{why}. The goal model could not take over."))
    }
}
