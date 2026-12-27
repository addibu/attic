//! Two-factor authentication with a one-time code (TOTP, RFC 6238), and recovery codes.
use crate::{
    Error, Result, State,
    auth::{self, Ip, User, fingerprint},
    now, random,
};
use axum::{Json, extract::State as Ax, http::StatusCode};
use hmac::{Hmac, KeyInit, Mac};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::net::Ipv4Addr;

const STEP: i64 = 30;
const RECOVERY: usize = 8;
const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

fn base32(bytes: &[u8]) -> String {
    let bits: Vec<u8> = bytes.iter().flat_map(|b| (0..8).rev().map(move |n| b >> n & 1)).collect();
    bits.chunks(5).map(|c| ALPHABET[c.iter().chain([0; 5].iter()).take(5).fold(0usize, |v, b| v * 2 + usize::from(*b))] as char).collect()
}
pub fn unbase32(text: &str) -> Option<Vec<u8>> {
    let mut bits = vec![];
    for c in text.bytes() {
        let v = ALPHABET.iter().position(|a| *a == c)?;
        bits.extend((0..5).rev().map(|n| (v >> n & 1) as u8));
    }
    Some(bits.chunks_exact(8).map(|c| c.iter().fold(0, |v, b| v << 1 | b)).collect())
}
pub fn code(secret: &[u8], step: i64) -> String {
    let mut mac = Hmac::<sha1::Sha1>::new_from_slice(secret).expect("any length will do");
    mac.update(&step.to_be_bytes());
    let h = mac.finalize().into_bytes();
    let at = usize::from(h[19] & 15);
    let n = u32::from_be_bytes([h[at] & 0x7f, h[at + 1], h[at + 2], h[at + 3]]);
    format!("{:06}", n % 1_000_000)
}
/// The step matching this code, give or take 30 seconds: the phone's clock may be off.
fn matching(secret: &str, given: &str) -> Option<i64> {
    let (secret, step) = (unbase32(secret)?, now() / 1000 / STEP);
    [step, step - 1, step + 1].into_iter().find(|s| code(&secret, *s) == given)
}
fn tidy(code: &str) -> String {
    code.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase()
}

pub fn enabled(db: &Connection, user: &str) -> Result<bool> {
    Ok(db.query_row("SELECT totp IS NOT NULL FROM users WHERE id = ?", [user], |r| r.get(0))?)
}
/// Accepts a code from the phone or a recovery code, each only once.
/// To be called once the password has been checked.
pub fn verify(state: &State, user: &str, given: &str) -> Result<()> {
    // Counted per account: whoever stole the password can change address.
    let (anyone, door) = (Ipv4Addr::UNSPECIFIED.into(), format!("code:{user}"));
    auth::attempt(state, anyone, &door)?;
    let given = tidy(given);
    let db = state.db();
    let secret: Option<String> = db.query_row("SELECT totp FROM users WHERE id = ?", [user], |r| r.get(0)).optional()?.flatten();
    let good = match secret.and_then(|s| matching(&s, &given)) {
        Some(step) => db.execute("UPDATE users SET totp_step = ?1 WHERE id = ?2 AND totp_step < ?1", params![step, user])? == 1,
        None => db.execute("DELETE FROM recovery WHERE user_id = ? AND code = ?", [user, &fingerprint(&given)])? == 1,
    };
    drop(db);
    if !good {
        return Err(Error::new(StatusCode::UNAUTHORIZED, "This code is not valid, or has already been used. Wait for the next one."));
    }
    auth::forgive(state, anyone, &door);
    Ok(())
}

#[derive(Deserialize)]
pub struct Start {
    password: String,
}
/// Offers a secret to put in the phone. Nothing is turned on until a first code has been given.
pub async fn start(Ax(state): Ax<State>, user: User, Ip(ip): Ip, Json(s): Json<Start>) -> Result<Json<Value>> {
    auth::confirm(&state, &user, ip, s.password).await?;
    let mut raw = [0u8; 20];
    getrandom::fill(&mut raw).map_err(crate::internal)?;
    let secret = base32(&raw);
    let name: String = user.name.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let uri = format!("otpauth://totp/Attic:{name}?secret={secret}&issuer=Attic");
    let qr = qrcode::QrCode::new(&uri).map_err(crate::internal)?;
    let width = qr.width();
    // A single path, which the interface draws itself.
    let path: String = qr.to_colors().iter().enumerate().filter(|(_, c)| **c == qrcode::Color::Dark).map(|(n, _)| format!("M{} {}h1v1h-1z", n % width, n / width)).collect();
    Ok(Json(json!({ "secret": secret, "uri": uri, "width": width, "path": path })))
}
#[derive(Deserialize)]
pub struct Enable {
    password: String,
    secret: String,
    code: String,
}
/// Turns two-factor authentication on and returns the recovery codes, shown only once.
pub async fn enable(Ax(state): Ax<State>, user: User, Ip(ip): Ip, Json(e): Json<Enable>) -> Result<Json<Value>> {
    auth::confirm(&state, &user, ip, e.password).await?;
    let step = matching(&e.secret, &tidy(&e.code)).filter(|_| e.secret.len() == 32);
    let step = step.ok_or_else(|| Error::new(StatusCode::BAD_REQUEST, "This is not the right code. Check the time on your phone, then try the next code."))?;
    let codes: Vec<String> = (0..RECOVERY).map(|_| random::<6>()).collect();
    let mut db = state.db();
    let tx = db.transaction()?;
    if enabled(&tx, &user.id)? {
        return Err(Error::new(StatusCode::CONFLICT, "Two-factor authentication is already on."));
    }
    tx.execute("UPDATE users SET totp = ?, totp_step = ? WHERE id = ?", params![e.secret, step, user.id])?;
    for c in &codes {
        tx.execute("INSERT INTO recovery VALUES (?, ?)", [&user.id, &fingerprint(c)])?;
    }
    tx.commit()?;
    let shown: Vec<String> = codes.iter().map(|c| [&c[..4], &c[4..8], &c[8..]].join("-")).collect();
    Ok(Json(json!({ "recovery": shown })))
}
#[derive(Deserialize)]
pub struct Disable {
    password: String,
    code: String,
}
pub async fn disable(Ax(state): Ax<State>, user: User, Ip(ip): Ip, Json(d): Json<Disable>) -> Result<StatusCode> {
    auth::confirm(&state, &user, ip, d.password).await?;
    verify(&state, &user.id, &d.code).map_err(|e| if e.0 == StatusCode::UNAUTHORIZED { Error(StatusCode::FORBIDDEN, e.1) } else { e })?;
    clear(&state.db(), &user.id)?;
    Ok(StatusCode::NO_CONTENT)
}
pub fn clear(db: &Connection, user: &str) -> rusqlite::Result<()> {
    db.execute("UPDATE users SET totp = NULL, totp_step = 0 WHERE id = ?", [user])?;
    db.execute("DELETE FROM recovery WHERE user_id = ?", [user]).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn follows_the_standard() {
        // Examples from RFC 6238, cut down to six digits.
        for (t, c) in [(59, "287082"), (1_111_111_109, "081804"), (1_234_567_890, "005924"), (20_000_000_000, "353130")] {
            assert_eq!(code(b"12345678901234567890", t / STEP), c);
        }
        assert_eq!(base32(b"foobar"), "MZXW6YTBOI");
        assert_eq!(unbase32(&base32(&[7; 20])).unwrap(), [7; 20]);
    }
}
