//! A tolerant reader for the stylesheets Better Lyrics themes are
//! written in: CSS, and RICS (its SCSS-like superset: nesting, `$name`
//! variables, `//` comments). Only what the theme import needs: a flat
//! rule list, variable lookup, and color, length and time values.
//!
//! Rules:
//! - Nothing is ever executed and no request is made; anything not
//!   understood is skipped, never an error.
//! - Input comes from strangers: text, nesting, rule count and variable
//!   expansion are all capped.
//! - Blocks that only apply in some other situation (small windows,
//!   printing, light mode, ...) are left out (`skip_at_rule`).

use crate::theme::Rgba;
use std::collections::HashMap;

/// Largest stylesheet accepted (the biggest published one is 300 KB).
pub const MAX_CSS_BYTES: usize = 2 * 1024 * 1024;
const MAX_DEPTH: usize = 24;
const MAX_RULES: usize = 20_000;
const MAX_SELECTOR: usize = 2_000;
/// Longest value after variables are filled in.
const MAX_VALUE: usize = 4_096;
const MAX_VAR_DEPTH: usize = 16;

/// One rule with its nesting already joined into full selectors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rule {
    pub(crate) selectors: Vec<String>,
    /// `(property, value)`, lowercase property, no `!important`.
    pub(crate) decls: Vec<(String, String)>,
}

/// A parsed stylesheet.
#[derive(Debug, Default)]
pub(crate) struct Sheet {
    pub(crate) rules: Vec<Rule>,
    /// Declarations of the native `@lyrics` block, by section path
    /// (`line`, `line:active`, `line focus before`).
    pub(crate) lyrics: Vec<(String, String, String)>,
    /// `@font-face` blocks.
    pub(crate) font_faces: Vec<Vec<(String, String)>>,
    /// `@import` addresses.
    pub(crate) imports: Vec<String>,
    /// `$name` variables.
    scss: HashMap<String, String>,
    /// `--name` custom properties.
    pub(crate) props: HashMap<String, String>,
}

/// Split at top-level `sep` characters (not inside parentheses,
/// brackets, braces or quotes), trimmed, empty parts dropped.
pub(crate) fn split_top(s: &str, sep: impl Fn(char) -> bool) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut quote, mut start) = (0usize, None, 0);
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[' | '{') => depth += 1,
            (None, ')' | ']' | '}') => depth = depth.saturating_sub(1),
            (None, _) if depth == 0 && sep(c) => {
                out.push(s[start..i].trim());
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(s[start..].trim());
    out.retain(|p| !p.is_empty());
    out
}

/// A page gradient: its colors in order, and how it runs.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Gradient {
    pub colors: Vec<Rgba>,
    /// Degrees from left to right, clockwise.
    pub angle: f32,
    pub radial: bool,
}

/// The first gradient in a `background` value, when it has two visible
/// colors or more.
pub(crate) fn gradient(value: &str) -> Option<Gradient> {
    let (radial, args) = match (
        call_in(value, "linear-gradient"),
        call_in(value, "radial-gradient"),
    ) {
        (Some(args), _) => (false, args),
        (None, Some(args)) => (true, args),
        (None, None) => return None,
    };
    let parts = split_top(args, |c| c == ',');
    // To the bottom unless it says so.
    let mut angle = 90.0;
    let mut colors = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        // "#fff 20%", "rgb(1 2 3) 0 50%": the color comes first.
        let head = split_top(part, char::is_whitespace);
        if let Some(c) = head.first().and_then(|c| color(c)) {
            colors.push(c);
        } else if i == 0 && !radial {
            let deg = part.trim().strip_suffix("deg");
            angle = match deg.and_then(|d| d.trim().parse::<f32>().ok()) {
                Some(d) => d - 90.0,
                None => match part.trim() {
                    "to right" => 0.0,
                    "to left" => 180.0,
                    "to top" => 270.0,
                    "to bottom right" | "to right bottom" => 45.0,
                    "to bottom left" | "to left bottom" => 135.0,
                    "to top right" | "to right top" => 315.0,
                    "to top left" | "to left top" => 225.0,
                    _ => 90.0,
                },
            };
        }
    }
    (colors.len() >= 2 && colors.iter().all(|c| c.a > 200)).then(|| Gradient {
        colors: colors.into_iter().map(|c| Rgba { a: 255, ..c }).collect(),
        angle: angle.rem_euclid(360.0),
        radial,
    })
}

/// What is between the parentheses of `name(...)`, anywhere in `s`.
fn call_in<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let at = s.find(&format!("{name}("))? + name.len() + 1;
    let mut depth = 1usize;
    for (i, c) in s[at..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Some(&s[at..at + i]);
        }
    }
    None
}

/// Comments out (`/* */`, and `//` to the end of the line outside
/// quotes and parentheses, where addresses live).
fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut chars = css.chars().peekable();
    let (mut quote, mut parens, mut last) = (None, 0usize, ' ');
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            // A quote never spans lines: a stray apostrophe must not
            // swallow the rest of the file.
            if c == q || c == '\n' {
                quote = None;
            }
        } else if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut prev = ' ';
            for n in chars.by_ref() {
                if prev == '*' && n == '/' {
                    break;
                }
                prev = n;
            }
            out.push(' ');
            last = ' ';
            continue;
        } else if c == '/' && chars.peek() == Some(&'/') && parens == 0 && last != ':' {
            for n in chars.by_ref() {
                if n == '\n' {
                    break;
                }
            }
            out.push('\n');
            last = '\n';
            continue;
        } else {
            match c {
                '"' | '\'' => quote = Some(c),
                '(' => parens += 1,
                ')' => parens = parens.saturating_sub(1),
                // Recover from an unclosed parenthesis.
                '{' | '}' => parens = 0,
                _ => {}
            }
        }
        out.push(c);
        last = c;
    }
    out
}

/// At-rules whose contents do not describe the normal look.
fn skip_at_rule(prelude: &str) -> bool {
    let p = prelude.to_ascii_lowercase();
    let name = p.split([' ', '(', '{']).next().unwrap_or_default();
    match name {
        "@media" | "@container" => [
            "light",
            "print",
            "max-width",
            "max-height",
            "max-aspect",
            "reduced",
            "contrast",
            "forced-colors",
            "portrait",
            "width <",
            "width<",
            "not ",
        ]
        .iter()
        .any(|w| p.contains(w)),
        "@supports" => p.contains("not "),
        "@layer" | "@scope" => false,
        _ => true,
    }
}

/// `when` conditions of an `@lyrics` block that hold for a normal
/// playing song in a window.
fn lyrics_condition_holds(prelude: &str) -> bool {
    let cond = prelude.trim().trim_start_matches("when").trim();
    !cond.contains(" or ")
        && cond.split(" and ").all(|c| {
            matches!(
                c.trim(),
                "richsync" | "playing" | "windowed" | "sdr" | "visible"
            )
        })
}

/// Where the parser is.
#[derive(Clone)]
enum Scope {
    Rules(Vec<String>),
    Lyrics(String),
    FontFace,
    /// `@property --name`: only its `initial-value` matters.
    Property(String),
}

struct Parser<'a> {
    src: &'a [u8],
    text: &'a str,
    at: usize,
    sheet: Sheet,
    root_props: HashMap<String, String>,
    /// Whether a branch of the latest `@if` was taken (for `@else`).
    if_taken: bool,
}

impl Parser<'_> {
    /// Jump past the `}` closing the block just entered.
    fn skip_block(&mut self) {
        let mut depth = 1;
        while self.at < self.src.len() && depth > 0 {
            match self.src[self.at] {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            self.at += 1;
        }
    }

    /// Text up to the next `;`, `{` or `}` at this level, and which it
    /// was (`None` at the end). `#{...}` belongs to the text.
    fn chunk(&mut self) -> (String, Option<u8>) {
        let start = self.at;
        let (mut quote, mut parens) = (None, 0usize);
        while self.at < self.src.len() {
            let c = self.src[self.at];
            if let Some(q) = quote {
                if c == q || c == b'\n' {
                    quote = None;
                }
            } else {
                match c {
                    b'"' | b'\'' => quote = Some(c),
                    b'(' => parens += 1,
                    b')' => parens = parens.saturating_sub(1),
                    b'#' if self.src.get(self.at + 1) == Some(&b'{') => {
                        self.at += 2;
                        self.skip_block();
                        continue;
                    }
                    b';' if parens > 0 => {}
                    b';' | b'{' | b'}' => {
                        let text = self.text[start..self.at].trim().to_string();
                        self.at += 1;
                        return (text, Some(c));
                    }
                    _ => {}
                }
            }
            self.at += 1;
        }
        (self.text[start..].trim().to_string(), None)
    }

    fn block(&mut self, scope: &Scope, depth: usize) {
        let mut decls: Vec<(String, String)> = Vec::new();
        loop {
            let (text, end) = self.chunk();
            if end == Some(b'{') {
                // Keep the cascade order: what came before the nested
                // block is its own rule.
                self.flush(scope, &mut decls);
                if depth >= MAX_DEPTH || self.sheet.rules.len() >= MAX_RULES {
                    self.skip_block();
                } else {
                    self.nested(&text, scope, depth);
                }
                continue;
            }
            self.statement(&text, scope, &mut decls);
            if end != Some(b';') {
                // A stray `}` at the top level closes nothing.
                if depth == 0 && end.is_some() {
                    continue;
                }
                break;
            }
        }
        self.flush(scope, &mut decls);
    }

    fn statement(&mut self, text: &str, scope: &Scope, decls: &mut Vec<(String, String)>) {
        if let Some(rest) = text.strip_prefix("@import") {
            if let Some(u) = urls(rest).into_iter().next().or_else(|| {
                let t = rest.trim().trim_matches(['"', '\'']);
                t.starts_with("https://").then(|| t.to_string())
            }) {
                self.sheet.imports.push(u);
            }
            return;
        }
        let Some((name, value)) = text.split_once(':') else {
            return;
        };
        if let Scope::Property(prop) = scope {
            if name.trim() == "initial-value" {
                let value = value.trim().to_string();
                self.sheet.props.entry(prop.clone()).or_insert(value);
            }
            return;
        }
        let name = name.trim();
        let mut value = value.trim();
        for flag in ["!important", "! important", "!default", "!global"] {
            value = value.trim_end_matches(flag).trim_end();
        }
        if name.is_empty() || name.starts_with('@') || value.is_empty() {
            return;
        }
        if let Some(var) = name.strip_prefix('$') {
            self.sheet.scss.insert(var.to_string(), value.to_string());
            return;
        }
        if name.starts_with("--") {
            if let Scope::Rules(selectors) = scope {
                let root = |s: &String| {
                    matches!(
                        s.to_ascii_lowercase().as_str(),
                        ":root" | "html" | "body" | "ytmusic-app" | "html:root" | ":root:root"
                    )
                };
                if selectors.iter().any(root) {
                    self.root_props.insert(name.to_string(), value.to_string());
                } else if selectors.iter().any(|s| !is_state(s)) {
                    self.sheet
                        .props
                        .entry(name.to_string())
                        .or_insert_with(|| value.to_string());
                }
            }
        }
        decls.push((name.to_ascii_lowercase(), value.to_string()));
    }

    /// An `@if` test on variables set so far: `==`, `!=` and plain
    /// switches are understood; anything else counts as true.
    fn condition(&self, cond: &str) -> bool {
        let side = |s: &str| {
            let v = self.sheet.resolve(s).unwrap_or_default();
            v.trim().trim_matches(['"', '\'', '(', ')']).to_string()
        };
        if let Some((a, b)) = cond.split_once("==") {
            side(a) == side(b)
        } else if let Some((a, b)) = cond.split_once("!=") {
            side(a) != side(b)
        } else {
            // A switch on its own: `@if $name`, `@if not $name`.
            let (off, name) = match cond.trim().strip_prefix("not ") {
                Some(rest) => ("true", rest),
                None => ("false", cond),
            };
            side(name) != off
        }
    }

    fn nested(&mut self, prelude: &str, scope: &Scope, depth: usize) {
        let branch = match prelude.strip_prefix("@else") {
            Some(rest) => {
                let cond = rest.trim().strip_prefix("if").unwrap_or_default();
                Some(!self.if_taken && self.condition(cond))
            }
            None => prelude.strip_prefix("@if").map(|c| self.condition(c)),
        };
        if let Some(run) = branch {
            if !run {
                if !prelude.starts_with("@else") {
                    self.if_taken = false;
                }
                return self.skip_block();
            }
            self.block(scope, depth + 1);
            // After the block: a nested `@if` has its own answer.
            self.if_taken = true;
            return;
        }
        if prelude.starts_with("@lyrics") {
            return self.block(&Scope::Lyrics(String::new()), depth + 1);
        }
        if prelude.starts_with("@font-face") {
            return self.block(&Scope::FontFace, depth + 1);
        }
        if let Some(name) = prelude.strip_prefix("@property") {
            return self.block(&Scope::Property(name.trim().to_string()), depth + 1);
        }
        let inner = match scope {
            _ if prelude.starts_with('@') => {
                if skip_at_rule(prelude) {
                    return self.skip_block();
                }
                scope.clone()
            }
            Scope::Lyrics(path) => {
                if prelude.starts_with("when") {
                    if !lyrics_condition_holds(prelude) {
                        return self.skip_block();
                    }
                    scope.clone()
                } else {
                    Scope::Lyrics(format!("{path} {prelude}").trim().to_string())
                }
            }
            Scope::FontFace | Scope::Property(_) => return self.skip_block(),
            Scope::Rules(parents) => Scope::Rules(join_selectors(parents, prelude)),
        };
        self.block(&inner, depth + 1);
    }

    fn flush(&mut self, scope: &Scope, decls: &mut Vec<(String, String)>) {
        if decls.is_empty() {
            return;
        }
        let decls = std::mem::take(decls);
        match scope {
            Scope::Rules(selectors) if !selectors.is_empty() => self.sheet.rules.push(Rule {
                selectors: selectors.clone(),
                decls,
            }),
            Scope::Rules(_) => {}
            Scope::Lyrics(path) => self
                .sheet
                .lyrics
                .extend(decls.into_iter().map(|(k, v)| (path.clone(), k, v))),
            Scope::FontFace => self.sheet.font_faces.push(decls),
            Scope::Property(_) => {}
        }
    }
}

/// A nested prelude joined onto each parent (`&` is the parent).
fn join_selectors(parents: &[String], prelude: &str) -> Vec<String> {
    let mut out = Vec::new();
    for child in split_top(prelude, |c| c == ',') {
        if parents.is_empty() {
            out.push(child.to_string());
        }
        for parent in parents {
            let full = if child.contains('&') {
                child.replace('&', parent)
            } else {
                format!("{parent} {child}")
            };
            if full.len() <= MAX_SELECTOR && out.len() < 256 {
                out.push(full);
            }
        }
    }
    // Nothing to attach to: keep the block from reading as top level.
    if out.is_empty() {
        out.push("?".to_string());
    }
    out
}

/// A selector's text with every `:not(...)` removed.
pub(crate) fn without_not(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find(":not(") {
        out.push_str(&rest[..i]);
        let mut depth = 0usize;
        let end = rest[i..].char_indices().find_map(|(j, c)| {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i + j + 1);
                    }
                }
                _ => {}
            }
            None
        });
        match end {
            Some(e) => rest = &rest[e..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// A selector that only matches in a passing state (hover, fullscreen,
/// picture in picture, ...) or a generated box.
pub(crate) fn is_state(selector: &str) -> bool {
    let full = selector.to_ascii_lowercase();
    // One singer's lines, or every line but one singer's.
    if full.contains("data-agent") {
        return true;
    }
    let s = without_not(&full);
    [
        "::",
        ":hover",
        ":focus",
        ":active",
        ":before",
        ":after",
        ":has(",
        ":disabled",
        "fullscreen",
        "video-mode",
        "-pip",
        "pip-",
        "data-no-lyrics",
        "is-mweb",
        "mini-player",
        "miniplayer",
        "player-page-open",
        "player-ui-state",
        "scrolling",
        "[light",
        "?",
    ]
    .iter()
    .any(|w| s.contains(w))
}

/// The tags, `#ids` and `.classes` of the element a selector styles
/// (its last part), lowercase.
pub(crate) fn subject(selector: &str) -> Vec<String> {
    let s = without_not(&selector.to_ascii_lowercase());
    let parts = split_top(&s, |c| c.is_whitespace() || matches!(c, '>' | '+' | '~'));
    let Some(last) = parts.last() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    // The page names its player bar by the slot it fills too.
    if last
        .replace(['"', '\''], "")
        .starts_with("[slot=player-bar]")
    {
        out.push("ytmusic-player-bar".to_string());
    }
    let mut token = String::new();
    let mut brackets = 0usize;
    for c in last.chars().chain([' ']) {
        match c {
            '[' => brackets += 1,
            ']' => brackets = brackets.saturating_sub(1),
            _ if brackets > 0 => continue,
            _ if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') => {
                token.push(c);
                continue;
            }
            _ => {}
        }
        // A `:pseudo` is not an element.
        if token.len() > 1 && !token.starts_with(':') {
            out.push(std::mem::take(&mut token));
        }
        token.clear();
        if matches!(c, '#' | '.' | ':') {
            token.push(c);
        }
    }
    out
}

/// Parse a stylesheet (anything over [`MAX_CSS_BYTES`] is refused).
pub(crate) fn parse(css: &str) -> Option<Sheet> {
    if css.len() > MAX_CSS_BYTES {
        return None;
    }
    let text = strip_comments(css);
    let mut p = Parser {
        src: text.as_bytes(),
        text: &text,
        at: 0,
        sheet: Sheet::default(),
        root_props: HashMap::new(),
        if_taken: false,
    };
    p.block(&Scope::Rules(Vec::new()), 0);
    let mut sheet = p.sheet;
    // Page-wide definitions win over ones for a single part.
    sheet.props.extend(p.root_props);
    Some(sheet)
}

/// Every `url(...)` target in a value.
pub(crate) fn urls(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = value;
    while let Some(i) = rest.find("url(") {
        rest = &rest[i + 4..];
        let Some(end) = rest.find(')') else {
            break;
        };
        out.push(rest[..end].trim().trim_matches(['"', '\'']).to_string());
        rest = &rest[end..];
    }
    out
}

/// The contents of `name(...)` when `s` is exactly that call.
fn call<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let head = s.get(..name.len())?;
    if !head.eq_ignore_ascii_case(name) {
        return None;
    }
    s[name.len()..].strip_prefix('(')?.strip_suffix(')')
}

impl Sheet {
    /// A custom property's or variable's value with every variable
    /// filled in.
    pub(crate) fn var(&self, name: &str) -> Option<String> {
        self.resolve(self.props.get(name)?)
    }

    /// `value` with `var()`, `$name` and `#{...}` filled in, or `None`
    /// when one of them has no value here.
    pub(crate) fn resolve(&self, value: &str) -> Option<String> {
        let mut budget = 256;
        self.fill(value, 0, &mut budget)
    }

    fn fill(&self, value: &str, depth: usize, budget: &mut usize) -> Option<String> {
        if depth > MAX_VAR_DEPTH || *budget == 0 {
            return None;
        }
        *budget -= 1;
        let mut out = String::new();
        let mut rest = value;
        loop {
            if out.len() > MAX_VALUE {
                return None;
            }
            let next = [rest.find("var("), rest.find("#{"), rest.find('$')]
                .into_iter()
                .flatten()
                .min();
            let Some(i) = next else {
                out.push_str(rest);
                return (out.len() <= MAX_VALUE).then_some(out);
            };
            out.push_str(&rest[..i]);
            let tail = &rest[i..];
            if let Some(body) = tail.strip_prefix('$') {
                let end = body
                    .find(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_')))
                    .unwrap_or(body.len());
                out.push_str(&self.fill(self.scss.get(&body[..end])?, depth + 1, budget)?);
                rest = &body[end..];
                continue;
            }
            let (open, close, skip) = if tail.starts_with("#{") {
                ('{', '}', 2)
            } else {
                ('(', ')', 4)
            };
            let mut level = 0usize;
            let end = tail.char_indices().find_map(|(j, c)| {
                if c == open {
                    level += 1;
                } else if c == close {
                    level = level.saturating_sub(1);
                    if level == 0 {
                        return Some(j);
                    }
                }
                None
            })?;
            let body = &tail[skip..end];
            rest = &tail[end + 1..];
            if open == '{' {
                out.push_str(&self.fill(body, depth + 1, budget)?);
                continue;
            }
            let (name, fallback) = match body.split_once(',') {
                Some((n, f)) => (n.trim(), Some(f.trim())),
                None => (body.trim(), None),
            };
            let own = self
                .props
                .get(name)
                .and_then(|v| self.fill(v, depth + 1, budget));
            out.push_str(&match (own, fallback) {
                (Some(v), _) => v,
                (None, Some(f)) => self.fill(f, depth + 1, budget)?,
                (None, None) => return None,
            });
        }
    }

    /// A value read as a length in pixels (see [`length`]).
    #[cfg(test)]
    pub(crate) fn length(&self, value: &str) -> Option<f32> {
        length(&self.resolve(value)?)
    }
}

/// Linear light to an sRGB byte.
fn encode(linear: f32) -> u8 {
    let c = linear.clamp(0.0, 1.0);
    let v = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (v * 255.0).round() as u8
}

fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// OKLab to sRGB (Björn Ottosson's published matrices).
fn oklab(l: f32, a: f32, b: f32, alpha: f32) -> Rgba {
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    Rgba::new(
        encode(4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_),
        encode(-1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_38 * s_),
        encode(-0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_),
        byte(alpha),
    )
}

fn hsl(h: f32, s: f32, l: f32, alpha: f32) -> Rgba {
    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let ch = |n: f32| {
        let k = (n + h.rem_euclid(360.0) / 30.0) % 12.0;
        l - s * l.min(1.0 - l) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    Rgba::new(byte(ch(0.0)), byte(ch(8.0)), byte(ch(4.0)), byte(alpha))
}

/// sRGB to OKLab, the inverse of [`oklab`].
fn to_oklab(c: Rgba) -> [f32; 3] {
    let lin = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (lin(c.r), lin(c.g), lin(c.b));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// Hue (degrees), saturation and lightness (0 to 100).
fn to_hsl(c: Rgba) -> [f32; 3] {
    let [r, g, b] = [c.r, c.g, c.b].map(|v| f32::from(v) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (l, d) = ((max + min) / 2.0, max - min);
    if d <= 0.0 {
        return [0.0, 0.0, l * 100.0];
    }
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    [h * 60.0, s * 100.0, l * 100.0]
}

/// `oklch(from <base> l calc(c * 0.5) h)`: each channel is a number,
/// one of the base color's own channels, or `calc()` over them.
fn relative(name: &str, base: Rgba, channels: &[&str]) -> Option<Rgba> {
    let rgb = [base.r, base.g, base.b].map(f32::from);
    // Channel names, their values, and what 100% of each is.
    let (names, own, whole) = match name {
        "oklch" => {
            let [l, a, b] = to_oklab(base);
            let h = b.atan2(a).to_degrees().rem_euclid(360.0);
            (["l", "c", "h"], [l, a.hypot(b), h], [1.0, 0.4, 360.0])
        }
        "oklab" => (["l", "a", "b"], to_oklab(base), [1.0, 0.4, 0.4]),
        "hsl" | "hsla" => (["h", "s", "l"], to_hsl(base), [360.0, 100.0, 100.0]),
        "rgb" | "rgba" => (["r", "g", "b"], rgb, [255.0; 3]),
        "color" => (["r", "g", "b"], rgb.map(|v| v / 255.0), [1.0; 3]),
        _ => return None,
    };
    // `color(from <base> <space> r g b)` names its space first.
    let space = (name == "color")
        .then(|| channels.first().copied())
        .flatten();
    let channels = &channels[usize::from(space.is_some())..];
    if space == Some("srgb-linear") {
        return None;
    }
    let mut v = [0.0; 3];
    for (i, slot) in v.iter_mut().enumerate() {
        let text = channels.get(i)?;
        *slot = match component(text, whole[i]) {
            Some(n) => n,
            None => {
                // Whole words only: the `c` of `calc` is not a channel.
                let mut filled = String::new();
                for word in text.split_inclusive(|c: char| !c.is_ascii_alphanumeric()) {
                    let end = word.trim_end_matches(|c: char| !c.is_ascii_alphanumeric());
                    match names.iter().position(|n| *n == end) {
                        Some(n) => filled.push_str(&format!("{:.5}", own[n])),
                        None => filled.push_str(end),
                    }
                    filled.push_str(&word[end.len()..]);
                }
                length(&filled)?
            }
        };
    }
    // Some themes keep numbers, not colors, in a color's channels:
    // whatever that gives is not a color to show.
    let odd = match name {
        "oklch" => v[1].abs() > 0.5,
        "oklab" => v[1].abs() > 0.5 || v[2].abs() > 0.5,
        _ => false,
    };
    if odd {
        return None;
    }
    Some(match name {
        "oklch" => {
            let (sin, cos) = v[2].to_radians().sin_cos();
            oklab(v[0], v[1] * cos, v[1] * sin, 1.0)
        }
        "oklab" => oklab(v[0], v[1], v[2], 1.0),
        "hsl" | "hsla" => hsl(v[0], v[1] / 100.0, v[2] / 100.0, 1.0),
        _ => {
            let [r, g, b] = v.map(|c| byte(c / whole[0]));
            Rgba::rgb(r, g, b)
        }
    })
}

/// A number, with `%` as a share of `whole`.
fn component(s: &str, whole: f32) -> Option<f32> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("none") {
        return Some(0.0);
    }
    let v = match s.strip_suffix('%') {
        Some(p) => p.trim().parse::<f32>().ok()? / 100.0 * whole,
        None => s.trim_end_matches("deg").parse::<f32>().ok()?,
    };
    v.is_finite().then_some(v)
}

fn named(s: &str) -> Option<Rgba> {
    let hex = match s {
        "transparent" => return Some(Rgba::new(0, 0, 0, 0)),
        "white" => "ffffff",
        "black" => "000000",
        "red" => "ff0000",
        "green" => "008000",
        "lime" => "00ff00",
        "blue" => "0000ff",
        "yellow" => "ffff00",
        "cyan" | "aqua" => "00ffff",
        "magenta" | "fuchsia" => "ff00ff",
        "orange" => "ffa500",
        "purple" => "800080",
        "pink" => "ffc0cb",
        "hotpink" => "ff69b4",
        "deeppink" => "ff1493",
        "gold" => "ffd700",
        "navy" => "000080",
        "teal" => "008080",
        "maroon" => "800000",
        "crimson" => "dc143c",
        "coral" => "ff7f50",
        "tomato" => "ff6347",
        "salmon" => "fa8072",
        "violet" => "ee82ee",
        "indigo" => "4b0082",
        "lavender" => "e6e6fa",
        "beige" => "f5f5dc",
        "ivory" => "fffff0",
        "skyblue" => "87ceeb",
        "whitesmoke" => "f5f5f5",
        "gainsboro" => "dcdcdc",
        "silver" => "c0c0c0",
        "lightgray" | "lightgrey" => "d3d3d3",
        "darkgray" | "darkgrey" => "a9a9a9",
        "gray" | "grey" => "808080",
        "dimgray" | "dimgrey" => "696969",
        _ => return None,
    };
    Rgba::parse(hex)
}

/// A CSS color: hex, a common name, `rgb()`, `hsl()`, `oklab()`,
/// `oklch()`, `color()`, `color-mix()`, `light-dark()` (its dark side)
/// and `from` colors (the source color with the new alpha). Wide-gamut
/// values are read as their sRGB neighbors.
pub(crate) fn color(value: &str) -> Option<Rgba> {
    color_at(value, 0)
}

fn color_at(value: &str, depth: usize) -> Option<Rgba> {
    if depth > 8 {
        return None;
    }
    let s = value.trim().to_ascii_lowercase();
    if let Some(hex) = s.strip_prefix('#') {
        // `#RGBA`: double each digit.
        if hex.len() == 4 {
            return Rgba::parse(&hex.chars().flat_map(|c| [c, c]).collect::<String>());
        }
        return Rgba::parse(hex);
    }
    if let Some(c) = named(&s) {
        return Some(c);
    }
    if let Some(args) = call(&s, "light-dark") {
        return color_at(split_top(args, |c| c == ',').get(1)?, depth + 1);
    }
    if let Some(args) = call(&s, "color-mix") {
        let parts = split_top(args, |c| c == ',');
        // `color [share%]`.
        let side = |p: &str| {
            let words = split_top(p, char::is_whitespace);
            let share = words
                .iter()
                .find(|w| w.ends_with('%'))
                .and_then(|w| component(w, 1.0));
            let c = words.iter().find(|w| !w.ends_with('%'))?;
            Some((color_at(c, depth + 1)?, share))
        };
        let (a, pa) = side(parts.get(1)?)?;
        let (b, pb) = side(parts.get(2)?)?;
        let share = match (pa, pb) {
            (Some(a), Some(b)) if a + b > 0.0 => b / (a + b),
            (Some(a), _) => 1.0 - a,
            (None, Some(b)) => b,
            (None, None) => 0.5,
        };
        // Mixed with their alpha, so a see-through side only fades.
        let (wa, wb) = (a.a as f32 * (1.0 - share), b.a as f32 * share);
        let total = wa + wb;
        if total <= 0.0 {
            return Some(Rgba::new(0, 0, 0, 0));
        }
        let mixed = a.mix(b, wb / total);
        return Some(Rgba {
            a: total.round().clamp(0.0, 255.0) as u8,
            ..mixed
        });
    }
    let (name, args) = ["rgba", "rgb", "hsla", "hsl", "oklab", "oklch", "color"]
        .iter()
        .find_map(|n| Some((*n, call(&s, n)?)))?;
    // `a, b, c, d` or `a b c / d`.
    let (body, slash) = match split_top(args, |c| c == '/').as_slice() {
        [b, a] => (b.to_string(), component(a, 1.0)),
        _ => (args.to_string(), None),
    };
    let mut parts = split_top(&body, |c| c == ',' || c.is_whitespace());
    if parts.first() == Some(&"from") {
        let base = color_at(parts.get(1)?, depth + 1)?;
        let alpha = slash.map_or(base.a, byte);
        return Some(Rgba {
            a: alpha,
            ..relative(name, base, &parts[2..])?
        });
    }
    let space = if name == "color" {
        if parts.is_empty() {
            return None;
        }
        Some(parts.remove(0))
    } else {
        None
    };
    let alpha = slash
        .or_else(|| component(parts.get(3)?, 1.0))
        .unwrap_or(1.0);
    let at = |i: usize, whole: f32| component(parts.get(i)?, whole);
    Some(match name {
        "rgb" | "rgba" => Rgba::new(
            byte(at(0, 255.0)? / 255.0),
            byte(at(1, 255.0)? / 255.0),
            byte(at(2, 255.0)? / 255.0),
            byte(alpha),
        ),
        "hsl" | "hsla" => {
            // Modern syntax allows bare numbers for percentages.
            let pct = |i: usize| {
                let v = at(i, 1.0)?;
                Some(if parts[i].ends_with('%') {
                    v
                } else {
                    v / 100.0
                })
            };
            hsl(at(0, 360.0)?, pct(1)?, pct(2)?, alpha)
        }
        "oklab" => oklab(at(0, 1.0)?, at(1, 0.4)?, at(2, 0.4)?, alpha),
        "oklch" => {
            let (l, c, h) = (at(0, 1.0)?, at(1, 0.4)?, at(2, 360.0)?);
            let (sin, cos) = h.to_radians().sin_cos();
            oklab(l, c * cos, c * sin, alpha)
        }
        _ => {
            let (r, g, b) = (at(0, 1.0)?, at(1, 1.0)?, at(2, 1.0)?);
            if space == Some("srgb-linear") {
                Rgba::new(encode(r), encode(g), encode(b), byte(alpha))
            } else {
                Rgba::new(byte(r), byte(g), byte(b), byte(alpha))
            }
        }
    })
}

/// The color a `background` paints: a plain color, or the first visible
/// stop of a gradient.
pub(crate) fn background_color(value: &str) -> Option<Rgba> {
    fn walk(value: &str, depth: usize) -> Option<Rgba> {
        if depth > 4 {
            return None;
        }
        let parts = split_top(value, |c| c == ',' || c.is_whitespace());
        let mut clear = None;
        for p in parts {
            let found = match color(p) {
                Some(c) => Some(c),
                None if p.contains("gradient(") => {
                    let inner = p.split_once('(').map_or("", |(_, r)| r);
                    walk(inner.strip_suffix(')').unwrap_or(inner), depth + 1)
                }
                None => None,
            };
            match found {
                Some(c) if c.a > 0 => return Some(c),
                Some(c) => clear = Some(c),
                None => {}
            }
        }
        clear
    }
    let v = value.trim();
    if v.eq_ignore_ascii_case("none") {
        return Some(Rgba::new(0, 0, 0, 0));
    }
    walk(v, 0)
}

/// The window their themes are drawn for (most store screenshots).
const WINDOW_W: f32 = 1920.0;
const WINDOW_H: f32 = 1080.0;

/// A length in pixels: `px`, `rem` / `em` (16px), `%` of a 48px round
/// control, plain numbers, `calc()`, `min()`, `max()`, `clamp()` and
/// Better Lyrics' `responsive()`. Sizes that depend on the window are
/// the ones of a [`WINDOW_W`] x [`WINDOW_H`] one.
pub(crate) fn length(value: &str) -> Option<f32> {
    let v = length_at(value.trim(), 0)?;
    v.is_finite().then_some(v)
}

fn length_at(s: &str, depth: usize) -> Option<f32> {
    let s = s.trim();
    if depth > 12 || s.is_empty() {
        return None;
    }
    let args = |name: &str| call(s, name).map(|a| split_top(a, |c| c == ','));
    if let Some(a) = args("responsive") {
        // `size, 1400px size, ...`: the last step the window reaches.
        let step = |p: &&str| {
            let (at, size) = p.trim().split_once(char::is_whitespace)?;
            let at = length_at(at, depth + 1).filter(|_| !at.starts_with('<'))?;
            (at <= WINDOW_W).then(|| length_at(size, depth + 1))?
        };
        return a[1..]
            .iter()
            .rev()
            .find_map(step)
            .or_else(|| length_at(a.first()?, depth + 1));
    }
    if let Some(a) = args("clamp") {
        let (lo, mid, hi) = (
            length_at(a.first()?, depth + 1)?,
            length_at(a.get(1)?, depth + 1),
            length_at(a.get(2)?, depth + 1)?,
        );
        return Some(mid.map_or((lo + hi) / 2.0, |m| m.min(hi).max(lo)));
    }
    for (name, pick) in [
        ("min", f32::min as fn(f32, f32) -> f32),
        ("max", f32::max as fn(f32, f32) -> f32),
    ] {
        if let Some(a) = args(name) {
            return a
                .iter()
                .filter_map(|p| length_at(p, depth + 1))
                .reduce(pick);
        }
    }
    if let Some(inner) = call(s, "calc").or_else(|| call(s, "")) {
        return length_at(inner, depth + 1);
    }
    // Arithmetic: CSS wants spaces around + and -, so split words.
    let words = split_top(s, char::is_whitespace);
    if let Some(i) = words.iter().rposition(|w| matches!(*w, "+" | "-")) {
        if i > 0 {
            let a = length_at(&words[..i].join(" "), depth + 1)?;
            let b = length_at(&words[i + 1..].join(" "), depth + 1)?;
            return Some(if words[i] == "+" { a + b } else { a - b });
        }
    }
    let products = split_top(s, |c| c == '*');
    if products.len() > 1 {
        return products
            .iter()
            .map(|p| length_at(p, depth + 1))
            .try_fold(1.0, |acc, v| Some(acc * v?));
    }
    if let [a, b] = split_top(s, |c| c == '/').as_slice() {
        let d = length_at(b, depth + 1)?;
        return (d != 0.0).then_some(length_at(a, depth + 1)? / d);
    }
    // `1rem 2rem`: the first corner or side.
    let first = *words.first()?;
    if words.len() > 1 {
        return length_at(first, depth + 1);
    }
    let unit_at = first
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
        .unwrap_or(first.len());
    let n: f32 = first[..unit_at].parse().ok()?;
    Some(match &first[unit_at..] {
        "" | "px" => n,
        "rem" | "em" => n * 16.0,
        "%" => n / 100.0 * 48.0,
        "vw" | "dvw" | "svw" | "lvw" => n / 100.0 * WINDOW_W,
        "vh" | "dvh" | "svh" | "lvh" => n / 100.0 * WINDOW_H,
        // The lyrics panel, the box their sizes are asked for in.
        "cqw" | "cqi" => n / 100.0 * WINDOW_W * 0.4,
        "cqh" | "cqb" => n / 100.0 * WINDOW_H * 0.8,
        _ => return None,
    })
}

/// A time in milliseconds (`450ms`, `0.45s`, a bare number is ms).
pub(crate) fn time_ms(value: &str) -> Option<f32> {
    let v = value.trim();
    let v = v.split_whitespace().next()?;
    let ms = if let Some(n) = v.strip_suffix("ms") {
        n.parse::<f32>().ok()?
    } else if let Some(n) = v.strip_suffix('s') {
        n.parse::<f32>().ok()? * 1000.0
    } else {
        v.parse::<f32>().ok()?
    };
    ms.is_finite().then_some(ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(v: &str) -> String {
        color(v).map_or_else(|| "none".into(), Rgba::to_hex)
    }

    #[test]
    fn nesting_variables_and_comments() {
        let s = parse(
            r#"
            @import url("https://fonts.googleapis.com/css2?family=A:wght@400;700&display=swap");
            // it's a line comment { with a brace
            @property --seed { syntax: "<color>"; initial-value: #b69df8; }
            $r: 2rem; /* block { comment */
            :root { --a: #112233; --b: var(--a); --loop: var(--loop); }
            ytmusic-player-page {
                color: red;
                #player, .x { border-radius: $r !important; }
                &[player-fullscreened] { --a: #fff; color: blue; }
                @media (max-width: 600px) { color: green; }
                @media (min-width: 600px) { color: pink; }
            }
            @keyframes k { from { color: red; } }
            @font-face { font-family: "F"; src: url(https://x/y.ttf); }
        "#,
        )
        .unwrap();
        assert_eq!(
            s.imports,
            ["https://fonts.googleapis.com/css2?family=A:wght@400;700&display=swap"]
        );
        assert_eq!(s.var("--b").as_deref(), Some("#112233"));
        assert_eq!(s.var("--loop"), None);
        assert_eq!(s.var("--seed").as_deref(), Some("#b69df8"));
        let radius = s
            .rules
            .iter()
            .find(|r| r.decls[0].0 == "border-radius")
            .unwrap();
        assert_eq!(
            radius.selectors,
            ["ytmusic-player-page #player", "ytmusic-player-page .x"]
        );
        assert_eq!(s.length(&radius.decls[0].1), Some(32.0));
        let colors: Vec<&str> = s
            .rules
            .iter()
            .flat_map(|r| &r.decls)
            .filter(|(k, _)| k == "color")
            .map(|(_, v)| v.as_str())
            .collect();
        assert_eq!(colors, ["red", "blue", "pink"]);
        assert_eq!(s.font_faces.len(), 1);
    }

    #[test]
    fn lyrics_block_by_section() {
        let s = parse(
            "@lyrics { line { color: #fff; focus { before { opacity: 1 0.5; } } }
             line:active { color: #0f0; }
             when richsync and playing { word { wobble: false; } }
             when fullscreen { line { color: #f00; } } }",
        )
        .unwrap();
        let got: Vec<(&str, &str)> = s
            .lyrics
            .iter()
            .map(|(p, _, v)| (p.as_str(), v.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("line", "#fff"),
                ("line focus before", "1 0.5"),
                ("line:active", "#0f0"),
                ("word", "false"),
            ]
        );
    }

    #[test]
    fn if_else_picks_one_branch() {
        let s = parse(
            "$m: right;
             a { @if $m == left { color: red; } @else if $m == right { color: blue; } @else { color: green; } }
             b { @if $m != left { color: pink; } @else { color: gold; } }
             $off: false;
             c { @if $off { color: red; } @else { color: teal; } }
             d { @if not $off { color: navy; } }",
        )
        .unwrap();
        let got: Vec<&str> = s.rules.iter().map(|r| r.decls[0].1.as_str()).collect();
        assert_eq!(got, ["blue", "pink", "teal", "navy"]);
    }

    #[test]
    fn colors_in_every_notation() {
        for (v, want) in [
            ("#abc", "#AABBCC"),
            ("#abcd", "#AABBCCDD"),
            ("rgba(255, 0, 0, .5)", "#FF000080"),
            ("rgb(100% 0% 0% / 50%)", "#FF000080"),
            ("hsl(120, 100%, 50%)", "#00FF00"),
            ("hsl(240 100 50)", "#0000FF"),
            ("color(display-p3 1 1 1 / 0.2)", "#FFFFFF33"),
            ("color(srgb-linear 1.2 1.2 1.2)", "#FFFFFF"),
            ("oklch(1 0 0 / 0.35)", "#FFFFFF59"),
            ("color(from #99ccff display-p3 r g b / 0.3)", "#99CCFF4D"),
            ("color-mix(in srgb, #ffffff 40%, transparent)", "#FFFFFF66"),
            ("color-mix(in srgb, #ffffff, #000000)", "#808080"),
            ("light-dark(#fff, #111111)", "#111111"),
            ("currentColor", "none"),
            ("rgb(1)", "none"),
            ("color()", "none"),
        ] {
            assert_eq!(hex(v), want, "{v}");
        }
        // Relative colors: kept, swapped and computed channels.
        assert_eq!(hex("rgb(from #102030 r g b)"), "#102030");
        assert_eq!(hex("rgb(from #102030 b calc(g * 2) 0)"), "#304000");
        assert_eq!(hex("hsl(from #ff0000 h s 25%)"), "#800000");
        let same = color("oklch(from #7c5cff l c h)").unwrap();
        assert!(same.r.abs_diff(0x7c) < 2 && same.g.abs_diff(0x5c) < 2 && same.b > 252);
        let dark = color("oklch(from #c3352e 0.2 0.02 h)").unwrap();
        assert!(dark.luminance() < 0.02 && dark.r > dark.b, "{dark:?}");
        // oklch red lands on red.
        let red = color("oklch(0.628 0.2577 29.23)").unwrap();
        assert!(red.r > 250 && red.g < 12 && red.b < 12, "{red:?}");
        assert_eq!(
            background_color("linear-gradient(90deg, transparent, #102030 60%)"),
            Rgba::parse("#102030")
        );
        assert_eq!(
            background_color("url(x.png) no-repeat #010203"),
            Rgba::parse("#010203")
        );
    }

    #[test]
    fn lengths_and_times() {
        for (v, want) in [
            ("12px", Some(12.0)),
            ("calc(3rem * 1.5)", Some(72.0)),
            ("calc(1rem + 4px - 2px)", Some(18.0)),
            ("clamp(1rem, 5vw, 3rem)", Some(48.0)),
            ("responsive(3rem, 1400px 4rem)", Some(64.0)),
            ("responsive(3rem, 2400px 4rem, <=1280px 2rem)", Some(48.0)),
            ("clamp(22px, 6.4cqi, 48px)", Some(48.0)),
            ("max(1rem, 20px)", Some(20.0)),
            ("50%", Some(24.0)),
            ("1rem 2rem", Some(16.0)),
            ("10vw", Some(192.0)),
            ("10zz", None),
            ("calc(1px / 0)", None),
        ] {
            assert_eq!(length(v), want, "{v}");
        }
        assert_eq!(time_ms("0.45s"), Some(450.0));
        assert_eq!(time_ms("166ms ease"), Some(166.0));
    }

    #[test]
    fn selectors_know_their_element_and_state() {
        assert_eq!(
            subject("ytmusic-app > #player.ytmusic-player-page:not(.y)[a=\"b c\"]"),
            ["#player", ".ytmusic-player-page"]
        );
        assert!(is_state("ytmusic-player-page[player-fullscreened] #x"));
        assert!(!is_state("ytmusic-player-page:not([player-fullscreened])"));
        assert!(is_state("a:hover"));
        // Duet lines: the other singer's side is not everyone's.
        assert!(is_state(".blyrics--line[data-agent=v2]"));
        assert!(is_state(".blyrics--line:not([data-agent=\"v1\"])"));
    }

    #[test]
    fn hostile_input_is_bounded() {
        // Deep nesting, an exponential variable and unclosed blocks.
        let deep = "a{".repeat(5_000);
        assert!(parse(&deep).is_some());
        let mut bomb = String::from(":root{--v0: xxxxxxxxxxxxxxxx;");
        for i in 1..30 {
            bomb.push_str(&format!("--v{i}: var(--v{0}) var(--v{0});", i - 1));
        }
        bomb.push('}');
        let s = parse(&bomb).unwrap();
        assert_eq!(s.var("--v29"), None);
        for broken in [
            "}}}",
            "a{b",
            "@lyrics {",
            "é{color:ü",
            "#{",
            "a{x:url(",
            "/*",
        ] {
            assert!(parse(broken).is_some(), "{broken}");
        }
        assert!(parse(&" ".repeat(MAX_CSS_BYTES + 1)).is_none());
    }
}
