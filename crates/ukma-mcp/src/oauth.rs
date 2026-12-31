//! The in-process OAuth broker (ADR-094, clean-room design port of the
//! OpenViking `oauth` surface — D6 C-a).
//!
//! Authorization code + PKCE (S256 only). One `Mutex`-guarded store, created
//! with `Services::in_memory()`, following the identity directory pattern.
//! The state does not survive a restart — that is the development profile,
//! stated plainly.
//!
//! Key hygiene (INV-18): the client secret, the authorization code, and the
//! access token are each rendered exactly once, at issue; at rest only a
//! SHA-256 digest is kept, never the raw value.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use memory_domain::domain::{
    Authorize, AuthorizeReceipt, ClientListResult, ClientRegister, ClientRegisterReceipt,
    ClientView, TokenExchange, TokenReceipt, TokenVerifyResult,
};
use rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};

/// The code time-to-live in seconds.
pub const CODE_TTL_SECS: u64 = 60;
/// The access token time-to-live in seconds.
pub const TOKEN_TTL_SECS: u64 = 3600;
/// Bytes of OS entropy in every credential (RM-A2): 256 bits.
pub const CREDENTIAL_ENTROPY_BYTES: usize = 32;

/// One registered client (the secret is stored as a digest only).
#[derive(Debug, Clone)]
struct ClientRecord {
    name: String,
    redirect_uri: String,
    /// The digest is the audit proof of digest-only storage (INV-18); the
    /// public-client flow never re-presents the secret, so it is never read
    /// back — stored, not rendered.
    #[allow(dead_code)]
    secret_digest: String,
    created_at: String,
}

/// One single-use authorization code (the challenge, not the verifier).
#[derive(Debug, Clone)]
struct CodeRecord {
    client_id: String,
    principal_id: String,
    scopes: Vec<String>,
    challenge: String,
    redirect_uri: String,
    expires_at: i64,
    used: bool,
}

/// One access token (the raw value is never stored).
#[derive(Debug, Clone)]
struct TokenRecord {
    principal_id: String,
    scopes: Vec<String>,
    expires_at: i64,
}

/// A broker failure mapped to the registered error set.
#[derive(Debug)]
pub enum OauthFailure {
    /// Unknown client / code / token (expired and unknown are indistinguishable).
    NotFound,
    /// A bad argument (method, redirect, or verifier mismatch; generic message).
    InvalidArgument(&'static str),
    /// The OS random source refused to produce bytes (RM-A2). Nothing is minted
    /// to cover for it: a predictable credential is worse than no credential.
    EntropyUnavailable(String),
}

impl std::fmt::Display for OauthFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => write!(f, "not found"),
            Self::InvalidArgument(message) => write!(f, "invalid argument: {message}"),
            Self::EntropyUnavailable(detail) => {
                write!(f, "the OS random source is unavailable: {detail}")
            }
        }
    }
}

/// The broker: clients, single-use codes, and TTL-bound tokens.
#[derive(Debug, Default)]
pub struct OAuthBroker {
    clients: BTreeMap<String, ClientRecord>,
    codes: BTreeMap<String, CodeRecord>,
    tokens: BTreeMap<String, TokenRecord>,
}

/// Fill `bytes` from the OS CSPRNG; a refusal is an error (RM-A2).
fn fill_entropy(bytes: &mut [u8]) -> Result<(), OauthFailure> {
    OsRng
        .try_fill_bytes(bytes)
        .map_err(|error| OauthFailure::EntropyUnavailable(error.to_string()))
}

/// A one-time credential minted from the OS CSPRNG.
///
/// Never from a sequence counter or the clock: either would let a holder of one
/// credential derive (or guess) the next one.
fn mint_from(
    prefix: &str,
    fill: impl Fn(&mut [u8]) -> Result<(), OauthFailure>,
) -> Result<String, OauthFailure> {
    let mut bytes = [0u8; CREDENTIAL_ENTROPY_BYTES];
    fill(&mut bytes)?;
    let body: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!("{prefix}{body}"))
}

/// BASE64URL without padding (RFC 7636).
fn base64url(input: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(chunk.get(1).copied().unwrap_or(0));
        let b2 = u32::from(chunk.get(2).copied().unwrap_or(0));
        let bits = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[((bits >> 18) & 0x3f) as usize] as char);
        out.push(ALPHABET[((bits >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[((bits >> 6) & 0x3f) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[(bits & 0x3f) as usize] as char);
        }
    }
    out
}

impl OAuthBroker {
    /// A fresh, empty broker (the development profile; no persistence).
    pub fn new() -> Self {
        Self::default()
    }

    /// The current wall clock in whole seconds (the handlers inject it in
    /// tests).
    pub fn now() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }

    /// The SHA-256 digest of a secret; only this is stored (INV-18).
    pub fn digest(secret: &str) -> String {
        let digest = Sha256::digest(secret.as_bytes());
        let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        format!("sha256:{hex}")
    }

    /// `oauth.client_register`: mint a client id + secret (the secret is
    /// rendered exactly once, here).
    ///
    /// Both values are OS entropy (RM-A2); a refused entropy read registers
    /// nothing and is reported as an error, never as a weaker credential.
    pub fn register_client(
        &mut self,
        request: &ClientRegister,
        now: i64,
    ) -> Result<ClientRegisterReceipt, OauthFailure> {
        self.register_client_from(request, now, fill_entropy)
    }

    /// [`Self::register_client`] with an explicit entropy source (the seam).
    fn register_client_from(
        &mut self,
        request: &ClientRegister,
        now: i64,
        fill: impl Fn(&mut [u8]) -> Result<(), OauthFailure>,
    ) -> Result<ClientRegisterReceipt, OauthFailure> {
        let client_id = mint_from("client-", &fill)?;
        let secret = mint_from("ocs-", &fill)?;
        let created_at = rfc3339(now);
        self.clients.insert(
            client_id.clone(),
            ClientRecord {
                name: request.name.clone(),
                redirect_uri: request.redirect_uri.clone(),
                secret_digest: Self::digest(&secret),
                created_at: created_at.clone(),
            },
        );
        Ok(ClientRegisterReceipt {
            client_id,
            client_secret: Some(secret),
            redirect_uri: request.redirect_uri.clone(),
            created_at,
        })
    }

    /// `oauth.client_list`: the registered clients (the secret never renders).
    pub fn list_clients(&self) -> ClientListResult {
        ClientListResult {
            clients: self
                .clients
                .iter()
                .map(|(client_id, record)| ClientView {
                    client_id: client_id.clone(),
                    name: record.name.clone(),
                    redirect_uri: record.redirect_uri.clone(),
                    created_at: record.created_at.clone(),
                })
                .collect(),
        }
    }

    /// `oauth.authorize`: bind a single-use code to (client, challenge,
    /// principal). S256 only; the redirect URI must be the registered one.
    #[allow(clippy::too_many_arguments)]
    pub fn authorize(
        &mut self,
        request: &Authorize,
        principal_id: &str,
        scopes: Vec<String>,
        now: i64,
    ) -> Result<AuthorizeReceipt, OauthFailure> {
        self.authorize_from(request, principal_id, scopes, now, fill_entropy)
    }

    /// [`Self::authorize`] with an explicit entropy source (the seam).
    #[allow(clippy::too_many_arguments)]
    fn authorize_from(
        &mut self,
        request: &Authorize,
        principal_id: &str,
        scopes: Vec<String>,
        now: i64,
        fill: impl Fn(&mut [u8]) -> Result<(), OauthFailure>,
    ) -> Result<AuthorizeReceipt, OauthFailure> {
        // Every mutating operation drops expired/used state first, so a
        // long-lived process does not accumulate dead codes and tokens.
        self.purge_expired(now);
        let record = self
            .clients
            .get(&request.client_id)
            .cloned()
            .ok_or(OauthFailure::NotFound)?;
        if request.code_challenge_method != "S256" {
            return Err(OauthFailure::InvalidArgument(
                "the challenge method must be S256",
            ));
        }
        if request.redirect_uri != record.redirect_uri {
            return Err(OauthFailure::InvalidArgument(
                "the redirect URI does not match the registered client",
            ));
        }
        // Mint before inserting: a refused entropy read binds no code.
        let code = mint_from("ac-", &fill)?;
        self.codes.insert(
            code.clone(),
            CodeRecord {
                client_id: request.client_id.clone(),
                principal_id: principal_id.to_string(),
                scopes,
                challenge: request.code_challenge.clone(),
                redirect_uri: request.redirect_uri.clone(),
                expires_at: now + CODE_TTL_SECS as i64,
                used: false,
            },
        );
        Ok(AuthorizeReceipt {
            code,
            redirect_uri: request.redirect_uri.clone(),
            expires_in_secs: CODE_TTL_SECS,
        })
    }

    /// `oauth.token`: exchange a single-use code for an access token.
    /// The code is burned on the first exchange; a PKCE mismatch or an
    /// expired/unknown code is a generic failure (a probe cannot tell them
    /// apart).
    pub fn exchange_token(
        &mut self,
        request: &TokenExchange,
        now: i64,
    ) -> Result<TokenReceipt, OauthFailure> {
        self.exchange_token_from(request, now, fill_entropy)
    }

    /// [`Self::exchange_token`] with an explicit entropy source (the seam).
    fn exchange_token_from(
        &mut self,
        request: &TokenExchange,
        now: i64,
        fill: impl Fn(&mut [u8]) -> Result<(), OauthFailure>,
    ) -> Result<TokenReceipt, OauthFailure> {
        // Purge before looking the code up: an expired code is then
        // indistinguishable from an unknown one (both `NOT_FOUND`), which is
        // the documented probe resistance.
        self.purge_expired(now);
        let code_record = self
            .codes
            .get(&request.code)
            .cloned()
            .ok_or(OauthFailure::NotFound)?;
        if code_record.used
            || now >= code_record.expires_at
            || code_record.client_id != request.client_id
            || code_record.redirect_uri != request.redirect_uri
        {
            // Burn the attempt either way: a reused or stale code must not
            // be distinguishable from an unknown one.
            if let Some(slot) = self.codes.get_mut(&request.code) {
                slot.used = true;
            }
            return Err(OauthFailure::NotFound);
        }
        // PKCE (S256): BASE64URL(SHA256(verifier)) must equal the challenge.
        let expected = base64url(Sha256::digest(request.code_verifier.as_bytes()).as_slice());
        if expected != code_record.challenge {
            if let Some(slot) = self.codes.get_mut(&request.code) {
                slot.used = true;
            }
            return Err(OauthFailure::InvalidArgument(
                "the code verifier does not match the registered challenge",
            ));
        }
        // Mint before burning the code: a refused entropy read must not
        // destroy a code the caller can still exchange.
        let token = mint_from("oct-", &fill)?;
        // The code is single-use: burn it on the successful exchange.
        if let Some(slot) = self.codes.get_mut(&request.code) {
            slot.used = true;
        }
        let principal_id = code_record.principal_id.clone();
        let scopes = code_record.scopes.clone();
        self.tokens.insert(
            Self::digest(&token),
            TokenRecord {
                principal_id: principal_id.clone(),
                scopes: scopes.clone(),
                expires_at: now + TOKEN_TTL_SECS as i64,
            },
        );
        Ok(TokenReceipt {
            access_token: token,
            expires_in_secs: TOKEN_TTL_SECS,
            principal_id,
            scopes,
        })
    }

    /// `oauth.verify`: introspect a live token (an expired or unknown token
    /// is `NOT_FOUND`, never a false here).
    pub fn verify_token(&self, token: &str, now: i64) -> Result<TokenVerifyResult, OauthFailure> {
        let record = self
            .tokens
            .get(&Self::digest(token))
            .cloned()
            .filter(|record| now < record.expires_at)
            .ok_or(OauthFailure::NotFound)?;
        Ok(TokenVerifyResult {
            principal_id: record.principal_id,
            scopes: record.scopes,
            expires_at: rfc3339(record.expires_at),
        })
    }

    /// Drop expired codes and tokens (called on each mutating operation so a
    /// long-lived process does not accumulate dead state).
    pub fn purge_expired(&mut self, now: i64) {
        self.codes
            .retain(|_, record| now < record.expires_at && !record.used);
        self.tokens.retain(|_, record| now < record.expires_at);
    }
}

/// An RFC 3339 whole-second instant (UTC).
fn rfc3339(now: i64) -> String {
    // 951_623_040_000_000_000 ns is 2000-01-01T00:00:00Z.
    const EPOCH_NS: i64 = 946_684_800;
    let days = (EPOCH_NS + now) / 86_400 - 10_957;
    let secs_of_day = (EPOCH_NS + now) % 86_400;
    let (h, m, s) = (
        secs_of_day / 3600,
        (secs_of_day % 3600) / 60,
        secs_of_day % 60,
    );
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{h:02}:{m:02}:{s:02}Z")
}

/// Days since 1970-01-01 → (year, month, day). The standard proleptic
/// Gregorian calendar (Howard Hinnant's `civil_from_days`).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (yoe * 365 + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_736_928_000; // 2025-01-15T09:20:00Z

    fn broker() -> OAuthBroker {
        OAuthBroker::new()
    }

    fn register(b: &mut OAuthBroker) -> String {
        b.register_client(
            &ClientRegister {
                name: "studio".to_string(),
                redirect_uri: "https://studio.local/cb".to_string(),
            },
            T0,
        )
        .expect("register")
        .client_id
    }

    /// A client registration request for the shared redirect URI.
    fn client() -> ClientRegister {
        ClientRegister {
            name: "studio".to_string(),
            redirect_uri: "https://studio.local/cb".to_string(),
        }
    }

    /// An authorization request against `client_id` with the RFC 7636 challenge.
    fn authorization(client_id: &str) -> Authorize {
        Authorize {
            client_id: client_id.to_string(),
            code_challenge: challenge(),
            code_challenge_method: "S256".to_string(),
            redirect_uri: "https://studio.local/cb".to_string(),
        }
    }

    /// A token exchange with the matching RFC 7636 verifier.
    fn exchange(client_id: &str, code: &str) -> TokenExchange {
        TokenExchange {
            client_id: client_id.to_string(),
            code: code.to_string(),
            code_verifier: VERIFIER.to_string(),
            redirect_uri: "https://studio.local/cb".to_string(),
        }
    }

    /// An entropy source that refuses, byte-writing garbage on the way out so a
    /// caller cannot mistake the buffer for a credential.
    fn refused(bytes: &mut [u8]) -> Result<(), OauthFailure> {
        bytes.fill(0);
        Err(OauthFailure::EntropyUnavailable("no entropy".to_string()))
    }

    /// RFC 7636 S256 verifier and challenge.
    const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXw";
    const CHALLENGE: &str = "LjpMKJRsJ-95DtvIeU9GCxhTWmmqrdNTCHRavuE4Z7U";

    fn challenge() -> String {
        base64url(Sha256::digest(VERIFIER.as_bytes()).as_slice())
    }

    #[test]
    fn base64url_matches_rfc4648_vectors() {
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
        assert_eq!(base64url(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn pkce_s256_matches_an_independent_rfc7636_vector() {
        assert_eq!(challenge(), CHALLENGE);
    }

    #[test]
    fn the_secret_is_rendered_exactly_once() {
        let mut b = broker();
        let receipt = b
            .register_client(
                &ClientRegister {
                    name: "studio".to_string(),
                    redirect_uri: "https://studio.local/cb".to_string(),
                },
                T0,
            )
            .expect("register");
        let secret = receipt.client_secret.clone().unwrap();
        assert!(!secret.is_empty());
        // The view never carries the secret.
        let list = b.list_clients();
        let view = list
            .clients
            .iter()
            .find(|c| c.client_id == receipt.client_id)
            .unwrap();
        assert!(view.name == "studio");
        // The digest, not the raw value, is stored.
        assert_eq!(
            b.clients.get(&receipt.client_id).unwrap().secret_digest,
            OAuthBroker::digest(&secret)
        );
    }

    #[test]
    fn the_full_pkce_flow_issues_a_verifiable_token() {
        let mut b = broker();
        let client_id = register(&mut b);
        let receipt = b
            .authorize(
                &Authorize {
                    client_id: client_id.clone(),
                    code_challenge: challenge(),
                    code_challenge_method: "S256".to_string(),
                    redirect_uri: "https://studio.local/cb".to_string(),
                },
                "principal-a",
                vec!["memory:read".to_string()],
                T0,
            )
            .expect("authorize");
        let token = b
            .exchange_token(
                &TokenExchange {
                    client_id,
                    code: receipt.code.clone(),
                    code_verifier: VERIFIER.to_string(),
                    redirect_uri: "https://studio.local/cb".to_string(),
                },
                T0 + 1,
            )
            .expect("token");
        assert_eq!(token.principal_id, "principal-a");
        assert_eq!(token.scopes, vec!["memory:read".to_string()]);
        let verify = b.verify_token(&token.access_token, T0 + 1).expect("verify");
        assert_eq!(verify.principal_id, "principal-a");
    }

    #[test]
    fn the_plain_method_is_rejected() {
        let mut b = broker();
        let client_id = register(&mut b);
        let error = b
            .authorize(
                &Authorize {
                    client_id,
                    code_challenge: "x".to_string(),
                    code_challenge_method: "plain".to_string(),
                    redirect_uri: "https://studio.local/cb".to_string(),
                },
                "principal-a",
                Vec::new(),
                T0,
            )
            .expect_err("plain is rejected");
        assert!(matches!(error, OauthFailure::InvalidArgument(_)));
    }

    #[test]
    fn a_code_is_single_use_and_ttl_bound() {
        let mut b = broker();
        let client_id = register(&mut b);
        let receipt = b
            .authorize(
                &Authorize {
                    client_id: client_id.clone(),
                    code_challenge: challenge(),
                    code_challenge_method: "S256".to_string(),
                    redirect_uri: "https://studio.local/cb".to_string(),
                },
                "principal-a",
                Vec::new(),
                T0,
            )
            .expect("authorize");
        let first = b.exchange_token(
            &TokenExchange {
                client_id: client_id.clone(),
                code: receipt.code.clone(),
                code_verifier: VERIFIER.to_string(),
                redirect_uri: "https://studio.local/cb".to_string(),
            },
            T0,
        );
        assert!(first.is_ok());
        // A replay of the same code is a generic not-found.
        let replay = b.exchange_token(
            &TokenExchange {
                client_id: client_id.clone(),
                code: receipt.code.clone(),
                code_verifier: VERIFIER.to_string(),
                redirect_uri: "https://studio.local/cb".to_string(),
            },
            T0,
        );
        assert!(matches!(replay, Err(OauthFailure::NotFound)));
        // An expired code is indistinguishable from an unknown one.
        let expired = b
            .authorize(
                &Authorize {
                    client_id,
                    code_challenge: challenge(),
                    code_challenge_method: "S256".to_string(),
                    redirect_uri: "https://studio.local/cb".to_string(),
                },
                "principal-a",
                Vec::new(),
                T0,
            )
            .expect("authorize 2");
        let stale = b.exchange_token(
            &TokenExchange {
                client_id: "client-x".to_string(),
                code: expired.code,
                code_verifier: VERIFIER.to_string(),
                redirect_uri: "https://studio.local/cb".to_string(),
            },
            T0 + CODE_TTL_SECS as i64,
        );
        assert!(matches!(stale, Err(OauthFailure::NotFound)));
    }

    #[test]
    fn a_verifier_mismatch_is_rejected_and_burns_the_code() {
        let mut b = broker();
        let client_id = register(&mut b);
        let receipt = b
            .authorize(
                &Authorize {
                    client_id: client_id.clone(),
                    code_challenge: challenge(),
                    code_challenge_method: "S256".to_string(),
                    redirect_uri: "https://studio.local/cb".to_string(),
                },
                "principal-a",
                Vec::new(),
                T0,
            )
            .expect("authorize");
        let error = b.exchange_token(
            &TokenExchange {
                client_id: client_id.clone(),
                code: receipt.code.clone(),
                code_verifier: "wrong-verifier-value".to_string(),
                redirect_uri: "https://studio.local/cb".to_string(),
            },
            T0,
        );
        assert!(matches!(error, Err(OauthFailure::InvalidArgument(_))));
        // The mismatch burns the code: even the right verifier now fails.
        let after = b.exchange_token(
            &TokenExchange {
                client_id,
                code: receipt.code,
                code_verifier: VERIFIER.to_string(),
                redirect_uri: "https://studio.local/cb".to_string(),
            },
            T0,
        );
        assert!(matches!(after, Err(OauthFailure::NotFound)));
    }

    #[test]
    fn an_unknown_client_and_token_are_not_found() {
        let mut b = broker();
        let error = b.authorize(
            &Authorize {
                client_id: "ghost".to_string(),
                code_challenge: challenge(),
                code_challenge_method: "S256".to_string(),
                redirect_uri: "https://studio.local/cb".to_string(),
            },
            "principal-a",
            Vec::new(),
            T0,
        );
        assert!(matches!(error, Err(OauthFailure::NotFound)));
        let token_error = b.verify_token("oct-unknown", T0);
        assert!(matches!(token_error, Err(OauthFailure::NotFound)));
    }

    #[test]
    fn an_expired_token_is_not_found() {
        let mut b = broker();
        let client_id = register(&mut b);
        let receipt = b
            .authorize(
                &Authorize {
                    client_id: client_id.clone(),
                    code_challenge: challenge(),
                    code_challenge_method: "S256".to_string(),
                    redirect_uri: "https://studio.local/cb".to_string(),
                },
                "principal-a",
                Vec::new(),
                T0,
            )
            .expect("authorize");
        let token = b
            .exchange_token(
                &TokenExchange {
                    client_id,
                    code: receipt.code,
                    code_verifier: VERIFIER.to_string(),
                    redirect_uri: "https://studio.local/cb".to_string(),
                },
                T0,
            )
            .expect("token");
        let after = b.verify_token(&token.access_token, T0 + TOKEN_TTL_SECS as i64);
        assert!(matches!(after, Err(OauthFailure::NotFound)));
    }

    #[test]
    fn mutating_operations_purge_expired_state() {
        let mut b = broker();
        let client_id = register(&mut b);
        // Issue a code and a token, then let both expire.
        let receipt = b
            .authorize(
                &Authorize {
                    client_id: client_id.clone(),
                    code_challenge: challenge(),
                    code_challenge_method: "S256".to_string(),
                    redirect_uri: "https://studio.local/cb".to_string(),
                },
                "principal-a",
                Vec::new(),
                T0,
            )
            .expect("authorize");
        let exchange = TokenExchange {
            client_id: client_id.clone(),
            code: receipt.code,
            code_verifier: VERIFIER.to_string(),
            redirect_uri: "https://studio.local/cb".to_string(),
        };
        b.exchange_token(&exchange, T0).expect("token");
        assert!(!b.codes.is_empty() && !b.tokens.is_empty());

        // Another authorize, long after both TTLs: the dead entries are gone.
        let later = T0 + TOKEN_TTL_SECS as i64 + 1;
        b.authorize(
            &Authorize {
                client_id,
                code_challenge: challenge(),
                code_challenge_method: "S256".to_string(),
                redirect_uri: "https://studio.local/cb".to_string(),
            },
            "principal-a",
            Vec::new(),
            later,
        )
        .expect("authorize");
        assert!(b.tokens.is_empty(), "expired tokens are purged");
        assert_eq!(b.codes.len(), 1, "only the fresh code remains");
    }

    /// Positive: every credential carries 256 bits of OS entropy.
    #[test]
    fn credentials_are_os_entropy_not_a_counter() {
        let mut b = broker();
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..100 {
            let receipt = b.register_client(&client(), T0).expect("register");
            let secret = receipt.client_secret.clone().expect("secret");
            assert!(
                receipt.client_id.starts_with("client-"),
                "{}",
                receipt.client_id
            );
            assert!(secret.starts_with("ocs-"), "{secret}");
            assert_eq!(secret.len(), "ocs-".len() + 2 * CREDENTIAL_ENTROPY_BYTES);
            assert_eq!(
                receipt.client_id.len(),
                "client-".len() + 2 * CREDENTIAL_ENTROPY_BYTES
            );
            assert!(secret["ocs-".len()..]
                .chars()
                .all(|c| c.is_ascii_hexdigit()));
            assert!(seen.insert(receipt.client_id), "client id collided");
            assert!(seen.insert(secret), "client secret collided");
        }
        // The same clock instant produced every one of those, so uniqueness
        // cannot have come from `now`.
        assert_eq!(seen.len(), 200);
    }

    /// Negative: the old (sequence, clock) formula is not what is minted, and
    /// the secret is no longer a function of the client id.
    #[test]
    fn no_credential_matches_the_sequence_and_clock_formula() {
        let mut b = broker();
        let receipt = b.register_client(&client(), T0).expect("register");
        let secret = receipt.client_secret.clone().expect("secret");
        for sequence in 1..=100u64 {
            assert_ne!(secret, format!("ocs-{sequence:016x}{T0:x}"));
            assert_ne!(receipt.client_id, format!("client-{sequence:016x}{T0:x}"));
        }
        // The old implementation made the secret readable off the client id:
        // both were `mint(prefix, sequence, now)`. That is now impossible.
        let derived = receipt.client_id.replacen("client-", "ocs-", 1);
        assert_ne!(
            secret, derived,
            "the secret is still a function of the client id"
        );

        let code = b
            .authorize(
                &authorization(&receipt.client_id),
                "principal-a",
                Vec::new(),
                T0,
            )
            .expect("authorize")
            .code;
        assert!(code.starts_with("ac-"), "{code}");
        assert_eq!(code.len(), "ac-".len() + 2 * CREDENTIAL_ENTROPY_BYTES);
        let token = b
            .exchange_token(&exchange(&receipt.client_id, &code), T0)
            .expect("token")
            .access_token;
        assert!(token.starts_with("oct-"), "{token}");
        assert_eq!(token.len(), "oct-".len() + 2 * CREDENTIAL_ENTROPY_BYTES);
    }

    /// Failure: a refused entropy read writes no client, no code and no token,
    /// and does not burn a code that was already minted.
    #[test]
    fn a_refused_entropy_read_writes_nothing() {
        let mut b = broker();
        assert!(matches!(
            b.register_client_from(&client(), T0, refused),
            Err(OauthFailure::EntropyUnavailable(_))
        ));
        assert!(b.clients.is_empty(), "a refused mint registered a client");

        let client_id = register(&mut b);
        assert!(matches!(
            b.authorize_from(
                &authorization(&client_id),
                "principal-a",
                Vec::new(),
                T0,
                refused
            ),
            Err(OauthFailure::EntropyUnavailable(_))
        ));
        assert!(b.codes.is_empty(), "a refused mint bound a code");

        let code = b
            .authorize(&authorization(&client_id), "principal-a", Vec::new(), T0)
            .expect("authorize")
            .code;
        assert!(matches!(
            b.exchange_token_from(&exchange(&client_id, &code), T0, refused),
            Err(OauthFailure::EntropyUnavailable(_))
        ));
        assert!(b.tokens.is_empty(), "a refused mint issued a token");
        // The code survived the refusal: it is still exchangeable, once.
        assert!(b.exchange_token(&exchange(&client_id, &code), T0).is_ok());
        assert!(matches!(
            b.exchange_token(&exchange(&client_id, &code), T0),
            Err(OauthFailure::NotFound)
        ));
    }

    /// Authorization: the "S256 only" and redirect-URI rules still run before
    /// entropy is drawn, so a refusal reports the rule and not the RNG.
    #[test]
    fn the_authorization_rules_run_before_entropy_is_drawn() {
        let mut b = broker();
        let client_id = register(&mut b);
        let plain = Authorize {
            client_id: client_id.clone(),
            code_challenge: "x".to_string(),
            code_challenge_method: "plain".to_string(),
            redirect_uri: "https://studio.local/cb".to_string(),
        };
        let refused_error = b
            .authorize_from(&plain, "principal-a", Vec::new(), T0, refused)
            .expect_err("plain is rejected");
        assert!(matches!(refused_error, OauthFailure::InvalidArgument(_)));
        assert!(b.codes.is_empty());
    }
}
