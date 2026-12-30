//! The standard library's cryptography against C2SP's Wycheproof vectors.
//!
//! The RFC vectors `stdlib.rs` pins show that good input gives the published
//! output. Wycheproof's are chosen to break implementations: out-of-range
//! encodings, low-order points, altered tags, scalars past the group order.
//! Their first run found one, `std::ed25519::verify` accepting a point whose
//! sign bit names an x that does not exist (RFC 8032 §5.1.3).
//!
//! The vectors are data under `tests/wycheproof/` (provenance and licence are
//! in its README). One tuonelang program reads a request per line and prints
//! an answer per line, so a backend is compiled once and not once per vector.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

/// A vector file: its name, SHA-256, and number of tests.
struct Suite {
    file: &'static str,
    sha256: &'static str,
    tests: usize,
}

const X25519: Suite = Suite {
    file: "x25519_test.json",
    sha256: "35c3f5231cf25cc640b524d403461deee9e49441d5d915a3a25b2c8ff5adbe7d",
    tests: 518,
};
const ED25519: Suite = Suite {
    file: "ed25519_test.json",
    sha256: "ea80ffebac085e21cb9d3e903e7fa2b448d96702da5b31f061d0b83b430b74b3",
    tests: 210,
};
const CHACHA20_POLY1305: Suite = Suite {
    file: "chacha20_poly1305_test.json",
    sha256: "fe61d25f90e1bde4461d00eafe61049e5f29bd999f36b766df9cda90906ad53d",
    tests: 325,
};
const HMAC_SHA256: Suite = Suite {
    file: "hmac_sha256_test.json",
    sha256: "2d201cfa61d1bf95e6f5d07d96634b4a348b31e8eaa277ad7c8d09677b7a743f",
    tests: 174,
};
const HKDF_SHA256: Suite = Suite {
    file: "hkdf_sha256_test.json",
    sha256: "bb2b462a38b251cb52a2aede706d6d4b62b26864f4e80c95497507ddb07c5f1e",
    tests: 86,
};
const PBKDF2_SHA256: Suite = Suite {
    file: "pbkdf2_hmacsha256_test.json",
    sha256: "1bf37af2cefe40c829ee9ecebb3505bb6424be8824bc97aa3e1c2076e860d192",
    tests: 60,
};

/// What the program must answer for one vector.
enum Expect {
    /// Exactly this line.
    Exactly(String),
    /// A line beginning with this: a tag truncated to its first bytes.
    Prefix(String),
    /// A line not beginning with this: an altered tag must not match.
    NotPrefix(String),
}

/// One request line and the answer it must get.
struct Case {
    name: String,
    request: String,
    expect: Expect,
}

/// The program under test. A request is an operation letter, then hex fields
/// (`-` when empty) separated by spaces; a number is a decimal field.
const PROGRAM: &str = r#"module wycheproof;

fn nibble(take c: Int) -> Int {
    if c >= 97 { c - 87 } else { c - 48 }
}

/// Where field `want` of `line` starts.
fn field_start(in line: Str, take want: Int) -> Int {
    var i = 0;
    var seen = 0;
    while i < std::str::len(line) && seen < want {
        if std::str::byte_at(line, i) == 32 {
            seen = seen + 1;
        }
        i = i + 1;
    }
    i
}

fn in_field(in line: Str, take i: Int) -> Bool {
    i < std::str::len(line) && std::str::byte_at(line, i) != 32
}

fn hex_field(in line: Str, take want: Int) -> Array[Int] {
    var out: Array[Int] = [];
    var i = field_start(line, want);
    while in_field(line, i) && std::str::byte_at(line, i) != 45 {
        let high = nibble(std::str::byte_at(line, i));
        std::array::push(out, high * 16 + nibble(std::str::byte_at(line, i + 1)));
        i = i + 2;
    }
    out
}

fn number_field(in line: Str, take want: Int) -> Int {
    var out = 0;
    var i = field_start(line, want);
    while in_field(line, i) {
        out = out * 10 + std::str::byte_at(line, i) - 48;
        i = i + 1;
    }
    out
}

fn show(in bytes: Array[Int]) {
    std::rt::write_string(1, std::crypto::to_hex(bytes));
    std::rt::write(1, "\n");
}

fn answer(in line: Str) {
    let op = std::str::byte_at(line, 0);
    if op == 120 {
        show(std::x25519::scalar_mult(hex_field(line, 1), hex_field(line, 2)));
    }
    if op == 101 {
        if std::ed25519::verify(hex_field(line, 1), hex_field(line, 2), hex_field(line, 3)) {
            std::rt::write(1, "accepted\n");
        } else {
            std::rt::write(1, "refused\n");
        }
    }
    if op == 99 {
        let key = hex_field(line, 1);
        let nonce = hex_field(line, 2);
        match std::chacha::aead_open(key, nonce, hex_field(line, 3), hex_field(line, 4)) {
            Some { value } => show(value),
            None => {
                std::rt::write(1, "refused\n");
            },
        }
    }
    if op == 115 {
        let key = hex_field(line, 1);
        let nonce = hex_field(line, 2);
        show(std::chacha::aead_seal(key, nonce, hex_field(line, 3), hex_field(line, 4)));
    }
    if op == 104 {
        show(std::crypto::hmac_sha256(hex_field(line, 1), hex_field(line, 2)));
    }
    if op == 107 {
        let prk = std::hkdf::extract(hex_field(line, 1), hex_field(line, 2));
        show(std::hkdf::expand(prk, hex_field(line, 3), number_field(line, 4)));
    }
    if op == 112 {
        let password = std::crypto::str_of_bytes(hex_field(line, 1));
        let salt = std::crypto::str_of_bytes(hex_field(line, 2));
        show(std::crypto::pbkdf2_sha256(
            std::string::as_str(password),
            std::string::as_str(salt),
            number_field(line, 3),
        ));
    }
}

fn main() -> Int {
    var input = std::string::empty();
    while std::rt::read_into(0, input, 65536) > 0 {}
    let text = std::string::as_str(input);
    var start = 0;
    var i = 0;
    while i < std::str::len(text) {
        if std::str::byte_at(text, i) == 10 {
            answer(std::str::slice(text, start, i));
            start = i + 1;
        }
        i = i + 1;
    }
    0
}
"#;

/// Load a suite, refusing a file that is not the pinned one, and pair every
/// test with its group.
fn load(suite: &Suite) -> Vec<(Value, Value)> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/wycheproof")
        .join(suite.file);
    let bytes = std::fs::read(&path).expect("the vector file is committed");
    assert_eq!(
        tuo_package::sha256::hex(&bytes),
        suite.sha256,
        "{} is not the pinned file; see tests/wycheproof/README.md",
        suite.file
    );
    let json: Value = serde_json::from_slice(&bytes).expect("the vector file is JSON");
    let mut tests = Vec::new();
    for group in json["testGroups"].as_array().expect("test groups") {
        for test in group["tests"].as_array().expect("tests") {
            tests.push((group.clone(), test.clone()));
        }
    }
    assert_eq!(tests.len(), suite.tests, "{}", suite.file);
    tests
}

/// A hex field of a test, as it is written in a request.
fn hex(test: &Value, key: &str) -> String {
    let text = test[key].as_str().expect("a hex field");
    if text.is_empty() { "-" } else { text }.to_owned()
}

fn has_flag(test: &Value, flag: &str) -> bool {
    let flags = test["flags"].as_array().expect("flags");
    flags.iter().any(|f| f.as_str() == Some(flag))
}

fn is(test: &Value, result: &str) -> bool {
    test["result"].as_str() == Some(result)
}

fn case(suite: &Suite, test: &Value, request: String, expect: Expect) -> Case {
    Case {
        name: format!(
            "{} tcId {} ({})",
            suite.file,
            test["tcId"],
            test["comment"].as_str().unwrap_or_default()
        ),
        request,
        expect,
    }
}

/// Build the program on one backend, ask it every case, and list every wrong
/// answer together.
fn check(name: &str, cases: &[Case]) {
    for release in [false, true] {
        let backend = if release { "llvm" } else { "cranelift" };
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join("wycheproof")
            .join(format!("{name}-{backend}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch directory is creatable");
        let source = dir.join("wycheproof.tuo");
        std::fs::write(&source, PROGRAM).expect("source is writable");
        let binary = dir.join("wycheproof");
        let mut build = Command::new(env!("CARGO_BIN_EXE_tuo"));
        build.arg("build").arg("-o").arg(&binary);
        if release {
            build.arg("--release");
        }
        let built = build.arg(&source).output().expect("the tuo binary runs");
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );

        let mut child = Command::new(&binary)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the program runs");
        let mut stdin = child.stdin.take().expect("stdin is piped");
        // The program reads all its input before it answers, so writing it
        // all first cannot deadlock.
        for case in cases {
            writeln!(stdin, "{}", case.request).expect("stdin is writable");
        }
        drop(stdin);
        let output = child.wait_with_output().expect("the program finishes");
        assert!(output.status.success(), "{backend}: {:?}", output.status);
        let text = String::from_utf8(output.stdout).expect("answers are ASCII");
        let answers: Vec<&str> = text.lines().collect();
        assert_eq!(answers.len(), cases.len(), "{backend}: one answer per case");

        let wrong: Vec<String> = cases
            .iter()
            .zip(&answers)
            .filter_map(|(case, &got)| match &case.expect {
                Expect::Exactly(want) if got != want => {
                    Some(format!("{}: got {got}, want {want}", case.name))
                }
                Expect::Prefix(want) if !got.starts_with(want) => {
                    Some(format!("{}: got {got}, want {want}...", case.name))
                }
                Expect::NotPrefix(bad) if got.starts_with(bad) => {
                    Some(format!("{}: matched the altered {bad}", case.name))
                }
                _ => None,
            })
            .collect();
        assert!(
            wrong.is_empty(),
            "{backend}: {} wrong of {}\n{}",
            wrong.len(),
            cases.len(),
            wrong.join("\n")
        );
    }
}

/// Every shared secret, `acceptable` ones included: those are the low-order
/// and non-canonical inputs, whose output RFC 7748 still defines. Refusing the
/// all-zero secret is the protocol's job, pinned for `std::tls` by
/// `tls_rejects_small_order_key_shares`.
#[test]
fn x25519() {
    let cases: Vec<Case> = load(&X25519)
        .iter()
        .map(|(_, t)| {
            let request = format!("x {} {}", hex(t, "private"), hex(t, "public"));
            case(&X25519, t, request, Expect::Exactly(hex(t, "shared")))
        })
        .collect();
    check("x25519", &cases);
}

/// `acceptable` here means a public key of small or mixed order. RFC 8032
/// permits accepting them and `std::ed25519::verify` does, so that is what is
/// pinned: a change either way should be a decision.
#[test]
fn ed25519() {
    let cases: Vec<Case> = load(&ED25519)
        .iter()
        .map(|(group, t)| {
            let key = hex(&group["publicKey"], "pk");
            let request = format!("e {key} {} {}", hex(t, "msg"), hex(t, "sig"));
            if is(t, "acceptable") {
                assert!(
                    has_flag(t, "SmallOrderPublicKey") || has_flag(t, "MixedOrderPublicKey"),
                    "an unclassified acceptable case: {t}"
                );
            }
            let want = if is(t, "invalid") {
                "refused"
            } else {
                "accepted"
            };
            case(&ED25519, t, request, Expect::Exactly(want.to_owned()))
        })
        .collect();
    check("ed25519", &cases);
}

/// Opening gives the message or refuses; sealing a valid case gives the
/// published ciphertext and tag.
#[test]
fn chacha20_poly1305() {
    let mut cases = Vec::new();
    for (_, t) in &load(&CHACHA20_POLY1305) {
        let sealed = format!(
            "{}{}",
            t["ct"].as_str().expect("ct"),
            t["tag"].as_str().expect("tag")
        );
        let inputs = format!("{} {} {}", hex(t, "key"), hex(t, "iv"), hex(t, "aad"));
        let valid = is(t, "valid");
        let opened = if valid {
            t["msg"].as_str().expect("msg").to_owned()
        } else {
            "refused".to_owned()
        };
        let open = format!("c {inputs} {sealed}");
        cases.push(case(&CHACHA20_POLY1305, t, open, Expect::Exactly(opened)));
        if valid {
            let seal = format!("s {inputs} {}", hex(t, "msg"));
            cases.push(case(&CHACHA20_POLY1305, t, seal, Expect::Exactly(sealed)));
        }
    }
    check("chacha20_poly1305", &cases);
}

/// Half the groups truncate the tag to 128 bits, so every tag is compared as
/// a prefix; for a 256-bit one that is the whole answer.
#[test]
fn hmac_sha256() {
    let cases: Vec<Case> = load(&HMAC_SHA256)
        .iter()
        .map(|(_, t)| {
            let request = format!("h {} {}", hex(t, "key"), hex(t, "msg"));
            let tag = hex(t, "tag");
            let expect = if is(t, "valid") {
                Expect::Prefix(tag)
            } else {
                Expect::NotPrefix(tag)
            };
            case(&HMAC_SHA256, t, request, expect)
        })
        .collect();
    check("hmac_sha256", &cases);
}

/// The `invalid` cases ask for more than 255 blocks, which `expand` answers
/// with nothing rather than a shorter key.
#[test]
fn hkdf_sha256() {
    let cases: Vec<Case> = load(&HKDF_SHA256)
        .iter()
        .map(|(_, t)| {
            let request = format!(
                "k {} {} {} {}",
                hex(t, "salt"),
                hex(t, "ikm"),
                hex(t, "info"),
                t["size"]
            );
            let want = t["okm"].as_str().expect("okm").to_owned();
            case(&HKDF_SHA256, t, request, Expect::Exactly(want))
        })
        .collect();
    check("hkdf_sha256", &cases);
}

/// `std::crypto::pbkdf2_sha256` derives one 32-byte block, so a longer key is
/// compared on its first block.
#[test]
fn pbkdf2_sha256() {
    let cases: Vec<Case> = load(&PBKDF2_SHA256)
        .iter()
        .map(|(_, t)| {
            let request = format!(
                "p {} {} {}",
                hex(t, "password"),
                hex(t, "salt"),
                t["iterationCount"]
            );
            let mut key = hex(t, "dk");
            key.truncate(64);
            case(&PBKDF2_SHA256, t, request, Expect::Prefix(key))
        })
        .collect();
    check("pbkdf2_sha256", &cases);
}
