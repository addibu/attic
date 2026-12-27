//! The language of the sentences sent to the person. They are written in English in the code;
//! `fr.txt` gives their French translation, and `tests/language.rs` checks that none is missing.
use axum::{
    Json,
    extract::{FromRequestParts, Request},
    http::{HeaderMap, header, request::Parts},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::{convert::Infallible, sync::OnceLock};

/// Based on `Accept-Language`. English when nothing is stated.
#[derive(Clone, Copy, PartialEq)]
pub enum Language {
    French,
    English,
}
impl Language {
    pub fn code(self) -> &'static str {
        if self == Language::English { "en" } else { "fr" }
    }
    pub fn of(headers: &HeaderMap) -> Self {
        let wanted = headers.get(header::ACCEPT_LANGUAGE).and_then(|v| v.to_str().ok()).unwrap_or_default().to_ascii_lowercase();
        wanted.split(',').find_map(|l| match l.trim().get(..2)? { "fr" => Some(Language::French), "en" => Some(Language::English), _ => None }).unwrap_or(Language::English)
    }
    pub fn say(self, text: String) -> String {
        if self == Language::French { french(&text).unwrap_or(text) } else { text }
    }
}
impl<S: Sync> FromRequestParts<S> for Language {
    type Rejection = Infallible;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Infallible> {
        Ok(Self::of(&parts.headers))
    }
}

/// "English = French" pairs. `{}` stands for a value, in the same order on both sides.
pub fn table() -> &'static [(&'static str, &'static str)] {
    static TABLE: OnceLock<Vec<(&str, &str)>> = OnceLock::new();
    TABLE.get_or_init(|| include_str!("fr.txt").lines().filter_map(|l| l.split_once(" = ")).collect())
}
fn french(text: &str) -> Option<String> {
    let all = table();
    all.iter().find(|(en, _)| *en == text).map(|(_, fr)| fr.to_string()).or_else(|| all.iter().find_map(|(en, fr)| Some(fill(fr, &values(en, text)?))))
}
/// The values of `text` at the `{}` places of the template, if it matches.
fn values<'a>(model: &str, text: &'a str) -> Option<Vec<&'a str>> {
    let mut parts = model.split("{}");
    let mut rest = text.strip_prefix(parts.next()?)?;
    let mut found = vec![];
    let mut parts = parts.peekable();
    while let Some(p) = parts.next() {
        let at = if parts.peek().is_none() { rest.len().checked_sub(p.len()).filter(|_| rest.ends_with(p))? } else { rest.find(p)? };
        found.push(&rest[..at]);
        rest = &rest[at + p.len()..];
    }
    (!found.is_empty() && rest.is_empty()).then_some(found)
}
fn fill(model: &str, values: &[&str]) -> String {
    let mut parts = model.split("{}");
    let mut out = parts.next().unwrap_or_default().to_string();
    for (p, v) in parts.zip(values) {
        out += v;
        out += p;
    }
    out
}

/// The sentence of an error, left in the response for `translate` to find.
#[derive(Clone)]
pub struct Spoken(pub String);
pub async fn translate(req: Request, next: Next) -> Response {
    let language = Language::of(req.headers());
    let mut res = next.run(req).await;
    if let Some(Spoken(text)) = res.extensions_mut().remove().filter(|_| language != Language::English) {
        *res.body_mut() = Json(serde_json::json!({ "error": language.say(text) })).into_response().into_body();
    }
    res
}
