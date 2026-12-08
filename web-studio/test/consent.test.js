// The console-side PKCE half (ADR-094): the challenge must be
// BASE64URL(SHA256(verifier)) exactly, or the token exchange cannot succeed.
import assert from 'node:assert/strict';
import test from 'node:test';

import {
  base64url,
  pkceChallenge,
  pkceVerifier,
  sha256,
  validateChatMessage,
  validateOauthClient,
  validateTokenExchange,
  validateVerifyToken,
} from '../src/consent.js';

const hex = (bytes) => bytes.map((x) => x.toString(16).padStart(2, '0')).join('');
const bytes = (s) => new Uint8Array([...s].map((c) => c.codePointAt(0)));

// NIST SHA-256 test vectors (FIPS 180-4).
test('sha256_matches_the_nist_vectors', () => {
  assert.equal(hex(sha256(new Uint8Array(0))), 'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855');
  assert.equal(hex(sha256(bytes('abc'))), 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad');
  assert.equal(
    hex(sha256(bytes('The quick brown fox jumps over the lazy dog'))),
    'd7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592',
  );
});

// The 56-byte vector (55 ASCII chars, block boundary at 55).
test('sha256_matches_the_55_char_vector', () => {
  const s = 'abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq';
  assert.equal(
    hex(sha256(bytes(s))),
    '248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1',
  );
});

// base64url: the RFC 4648 §5 vectors (no padding).
test('base64url_matches_rfc4648', () => {
  assert.equal(base64url([0x66, 0x6f, 0x6f]), 'Zm9v');
  assert.equal(base64url([0x66, 0x6f, 0x6f, 0x62]), 'Zm9vYg');
  assert.equal(base64url([0x66, 0x6f, 0x6f, 0x62, 0x61, 0x72]), 'Zm9vYmFy');
});

// The challenge is BASE64URL(SHA256(verifier)); the value below was
// cross-checked against node's native sha256 of the verifier.
test('pkce_challenge_is_base64url_of_sha256', () => {
  assert.equal(
    pkceChallenge('dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXw'),
    'LjpMKJRsJ-95DtvIeU9GCxhTWmmqrdNTCHRavuE4Z7U',
  );
});

test('pkce_verifier_is_in_the_rfc7636_length_range', () => {
  const verifier = pkceVerifier();
  assert.ok(verifier.length >= 43 && verifier.length <= 128, `length ${verifier.length}`);
  assert.match(verifier, /^[A-Za-z0-9\-._~]+$/);
});

test('the_verifier_and_challenge_are_deterministic_from_the_verifier', () => {
  const challenge = pkceChallenge('a-fixed-verifier-0123456789');
  assert.equal(challenge, pkceChallenge('a-fixed-verifier-0123456789'));
  assert.notEqual(challenge, pkceChallenge('a-different-verifier-0123456'));
});

test('client_registration_validation', () => {
  assert.equal(validateOauthClient('studio', 'https://example.com/cb'), null);
  assert.ok(validateOauthClient('', 'https://example.com/cb'));
  assert.ok(validateOauthClient('studio', 'http://example.com/cb'), 'the redirect must be https');
  assert.ok(validateOauthClient('studio', 'ftp://example.com/cb'));
});

test('token_exchange_validation', () => {
  assert.equal(validateTokenExchange('c1', 'code', 'verifier', 'https://example.com/cb'), null);
  assert.ok(validateTokenExchange('', 'code', 'verifier', 'https://example.com/cb'));
  assert.ok(validateTokenExchange('c1', '', 'verifier', 'https://example.com/cb'));
  assert.ok(validateTokenExchange('c1', 'code', '', 'https://example.com/cb'));
  assert.ok(validateTokenExchange('c1', 'code', 'verifier', ''));
});

test('verify_validation', () => {
  assert.equal(validateVerifyToken('tok_1'), null);
  assert.ok(validateVerifyToken(''));
});

test('chat_message_validation', () => {
  assert.equal(validateChatMessage('hello'), null);
  assert.ok(validateChatMessage(''), 'empty is not a turn');
  assert.ok(validateChatMessage('  '));
  assert.ok(validateChatMessage('x'.repeat(8193)), 'bounded like every other input');
  assert.equal(validateChatMessage('x'.repeat(8192)), null);
});
