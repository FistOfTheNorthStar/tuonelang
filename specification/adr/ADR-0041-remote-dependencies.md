# ADR-0041: Remote dependencies — git sources for `tdg.toml`, pinned by commit and checksum

- **Status:** proposed
- **Date:** 2026-11-28

## Context

A tuonelang package can depend only on another package that sits on the same
disk. Issue #100 asks for remote dependencies and says the design needs an ADR,
approved by the author, before any code is written. This ADR is that proposal.
Nothing in it is implemented. Every finding below was read from the code on
`main` at `4bd88ee`.

### What exists today

- **The manifest has one dependency kind.** `crates/tuo-package/src/manifest.rs`
  defines `DependencySource` with a single variant, `DependencySource::Path`.
  Its doc comment leaves "an obvious slot for a future `Registry`/`Git`
  variant". `parse_dependency_source` accepts an inline table with a `path`
  key and refuses everything else with
  `ManifestError::UnsupportedDependency`: "dependency `{key}` has no supported
  source; v0 supports only `path` dependencies". A unit test,
  `non_path_dependency_is_rejected`, pins that `x = { git = "u" }` is refused.
- **The lock has two source forms.** `crates/tuo-package/src/lockfile.rs` sets
  `LOCKFILE_VERSION = 1` ("Bumped only on a backwards-incompatible change to
  the file's shape"). `LockedSource` is `LockedSource::Root`, written `root`,
  or `LockedSource::Path`, written `path+<relative path>`. Any other prefix is
  `LockfileError::UnknownSource`. `Lockfile::to_toml` writes packages and
  dependency lists in name order behind a fixed banner, with no timestamp.
- **The lock is byte-identical across machines.** `resolve.rs`'s `relative_to`
  spells a path dependency relative to the root package, because "an absolute
  path would make `tdg.lock` differ between two checkouts of the same
  workspace".
- **Resolution walks the disk.** `resolve::resolve` follows path dependencies
  depth-first, refuses a cycle (`ResolveError::Cycle`) and two directories
  claiming one name (`ResolveError::DuplicateName`), and returns a
  `ResolvedGraph` in name order. `ResolvedGraph::to_lockfile` produces the lock.
- **Drift is a hard error, except for the root.** `verify_against_lock`
  returns `ResolveError::ChecksumMismatch` for the first package whose freshly
  computed checksum differs from its lock entry. It skips `LockedSource::Root`,
  the package under active development, and it skips a package the lock does
  not list. The CLI calls it from `resolve_and_lock` in
  `crates/tuo-cli/src/package.rs` before it rewrites `tdg.lock`.
- **The checksum is over module names and text.** `checksum_of` feeds each
  module's package-qualified name, a NUL, its text and a NUL into
  `sha256::hex`. `sha256.rs` is a hand-rolled SHA-256 pinned to FIPS-180-4
  vectors. `load_modules` reads only the `.tuo` files under the module root,
  in path order. The manifest and any other file in the package directory are
  not hashed.
- **The TOML is a hand-rolled subset.** `toml.rs` reads top-level key/values,
  `[table]` and `[[array-of-tables]]` headers, double-quoted strings,
  non-negative integers, arrays and inline tables. Keys must match
  `[A-Za-z0-9_-]` (`check_key`). The string reader stops at the first `"` and
  does not decode escapes, even though the writers emit them through
  `escape_string`. Anything else is a `TomlError`.
- **Editing.** `edit.rs` has `add_path_dependency` and `remove_dependency`.
  `tuo add <name> --path <p> [--manifest <dir>]` (`Command::Add` in
  `crates/tuo-cli/src/cli.rs`, where `--path` is required) calls the first,
  then re-resolves and rewrites the lock.
- **Layering.** `tuo-package` sits at layer 110 in
  `crates/tuo-cli/tests/dependency_policy.rs`, and its `Cargo.toml` has an
  empty `[dependencies]` table: it depends on no tuonelang stage crate and no
  third-party crate. Only `tuo-cli` (layer 120) reaches up to the compiler.
- **Host-tool precedents.** Linking runs `cc` through `Command::new("cc")` in
  `crates/tuo-cli/src/codegen.rs`. `crates/tuo-cli/src/bench.rs` runs `curl`
  with every argument passed as its own `Command::arg`, never through a shell.
- **Network-free test precedent.** `crates/tuo-cli/tests/bench_run.rs` has
  `fake_endpoint`, which binds `TcpListener` on `127.0.0.1:0` and answers from a
  thread, so the `curl` path is tested without the internet.

### The rule this ADR must respect

`CLAUDE.md` states the package convention plainly:

> v0 supports **local/path dependencies only** — a remote registry is a later
> addition and the format advertises no dependency kind the resolver cannot
> fetch.

So no manifest key, lock prefix or CLI flag for a remote source can land
before the resolver can fetch and verify it. That constrains the staging
below.

### What a remote source adds

A path dependency is trusted because the user put it on their disk. A remote
dependency is code that someone else controls, fetched over the network into a
directory shared by every project on the machine. The design has to answer
three questions that path dependencies never raised: which bytes are the
dependency (identity), how a later build proves it got the same bytes
(integrity), and how a hostile name, URL or tree is kept from writing outside
the cache or running a command (containment).

## Decision (proposed)

Support **git dependencies only**, pinned in `tdg.lock` by commit and by the
existing SHA-256 content checksum. Defer a registry to its own ADR. Fetch with
the host `git` binary from a new `fetch` module in `tuo-package`, which writes
every extracted file itself. Each point below gives the recommendation and the
alternatives it rejects.

### D1 — Spelling in `tdg.toml`

A git dependency is an inline table with a `git` URL and exactly one of `tag`
or `rev`:

```toml
[dependencies]
numeric = { path = "../numeric" }
util = { git = "https://git.example.org/util.git", tag = "v0.2.0" }
json = { git = "https://git.example.org/json.git", rev = "9c1e4a7b2d3f5e6a8b0c1d2e3f4a5b6c7d8e9f01" }
```

- `git` is the clone URL. It is either an `https://` URL or a **relative local
  repository** spelled `file:<relative path>`, for example
  `git = "file:../mirrors/util.git"` (D11).
  - The relative path is resolved against the directory of the manifest that
    declares it, as a `path` dependency is.
  - The lock records it relative to the root package, through the same
    `relative_to` that path dependencies use (D4). An absolute local path never
    reaches the lock.
  - Absolute `file:///…` URLs are refused.
  - `file:` is accepted only in manifests that are already on the user's disk:
    the root package and its path dependencies. In a manifest fetched from a
    git package it is refused, so a remote package cannot point the user's
    `tuo` at a repository elsewhere on their machine.
  - This is how a local mirror is used, and how the tests in D9 avoid the
    network without any test-only switch.
- `tag` names a tag. It is resolved to a commit once, when the dependency is
  added or updated, and the lock pins that commit (D4).
- `rev` is a full commit id: exactly 40 lowercase hex digits (SHA-1 object
  format) or 64 (SHA-256 object format). Abbreviated ids are refused, because
  they are ambiguous and their meaning can change as a repository grows.
- An entry with both `path` and `git`, with both `tag` and `rev`, with neither,
  or with any other key is a `ManifestError::UnsupportedDependency` naming the
  key.
- The key is still the package name, and it must equal the fetched package's
  own `[package].name`, as the walk already requires for path dependencies.

**It fits the existing TOML subset.** An inline table of string values with
the bare keys `git`, `tag` and `rev` is already accepted by `toml.rs`. No
extension is needed. One limit follows from the subset: a string value cannot
contain `"` or `\`, because the reader does not decode escapes. D11 refuses
those characters in URLs and tags anyway, so the limit costs nothing.

**Rejected:**

- **A `branch` key.** A branch moves, so "the dependency" would mean different
  bytes on different days. The lock would hide that until someone updates.
  A tag can move too, but moving a tag is a deliberate act, and the lock pins
  the commit regardless.
- **A registry spelling (`util = "0.2"` or `{ version = "0.2" }`) now.** There
  is no registry, no index format, no publishing story and no namespace
  owner. Adding the spelling would advertise a dependency kind the resolver
  cannot fetch, which `CLAUDE.md` forbids. Git hosting exists today and needs
  none of that. A registry needs its own ADR (Open question Q1).
- **Both git and registry in one step.** It doubles the security surface of
  the first implementation for no user who exists yet.
- **A `[dependencies.util]` sub-table form.** The subset has no dotted table
  headers, so it would need a TOML extension, and the inline form is what
  `Manifest::to_toml` already writes.

### D2 — Versions and resolution: one source per package name

A git dependency has no version requirement. It names one commit, directly
(`rev`) or through a tag resolved once (`tag`). The `[package].version` of the
fetched manifest stays what it is today: opaque, recorded in the lock, not
interpreted.

The graph keeps the rule it already has: **one package per name**. Two
dependents may reach the same package name only through the *same source*:

- the same path (today's rule in `walk`), or
- the same git source, which means the same lock spelling (D4): the same URL
  byte for byte, the same request (`tag` value or `rev` value), and the same
  resolved commit.

The comparison is on the lock spelling, not on the commit alone. So
`tag = "v0.2.0"` in one manifest and `rev = "<the commit v0.2.0 points at>"`
in another is a conflict, even though both name the same commit. The package
has one lock entry, and that entry records one request. D5 compares every
manifest entry that names the package against that one request, so two
spellings could never both agree with the lock. The user picks one spelling.

If two dependents name one package with different URLs, different requests,
different commits, or a path on one side and git on the other, resolution
fails with a new
`ResolveError::SourceConflict` that names the package, both dependents and
both sources:

```
error: two dependents disagree on `util`:
  `app` wants git+https://git.example.org/util.git?tag=v0.2.0
  `geometry` wants git+https://git.example.org/util.git?tag=v0.3.0
  a package name resolves to exactly one source; make the two entries agree
```

There is no automatic choice. The user fixes it by making the entries agree.

**Rejected:**

- **Semver ranges with "highest compatible wins"** (Cargo's model). It needs
  something that lists the available versions, which is a registry index, and
  a version syntax tuonelang has never defined. It belongs with Q1.
- **Several versions of one package side by side.** Module names are prefixed
  with the package name (`load_modules`), and that prefix is the import path.
  Two copies would collide in the `SourceMap` and in imports. Renaming one
  copy changes what the code means, which is not something a resolver should
  do silently.
- **"The root's entry wins."** It silently gives a dependency code it was not
  written against.

### D3 — The cache directory

Fetched sources live in one per-user cache, shared by every project:

- **Location.** `$TUO_CACHE_DIR` if set, otherwise `$XDG_CACHE_HOME/tuo` if
  `XDG_CACHE_HOME` is set, otherwise `$HOME/.cache/tuo`. If none of these
  exist, a fetch is an error that says to set `TUO_CACHE_DIR`. The path must be
  absolute, or it is refused.
- **Override.** `TUO_CACHE_DIR` is the only override. It is what tests set so
  they never touch the user's cache.
- **Layout.**

  ```
  <cache>/git/db/<url-key>.git/              a bare repository per URL (fetch target)
  <cache>/git/src/<url-key>/<name>-<commit>/            an extracted package, read-only after creation
  <cache>/git/src/<url-key>/<name>-<commit>/tdg.toml
  <cache>/git/src/<url-key>/<name>-<commit>/<module root>/**/*.tuo
  <cache>/tmp/<random>/                                   staging; renamed into src/ when complete
  ```

  `<url-key>` is the first 32 hex digits of the SHA-256 of the URL bytes (for
  a `file:` source, of the absolute repository path it resolved to). Putting
  it in the `src/` path means two URLs that serve the same commit id never
  share an extraction. No
  part of the URL text becomes a path component. `<name>` is a validated
  `PackageName` and `<commit>` is validated hex, so every directory name in the
  cache is drawn from `[a-z0-9_-]`.
- **Atomic.** An extraction is written to a fresh directory under `tmp/` and
  renamed into `src/` only when complete, so a killed fetch never leaves a
  half-written package that later looks valid. An existing `src/` entry is
  never rewritten in place. If its checksum is wrong, it is deleted and
  extracted again (D7).
- **Only the package's sources are extracted.** The manifest and the `.tuo`
  files under its module root, nothing else (D8).

**Rejected:**

- **Vendoring into the project (`<root>/.tuo/deps/`)** as the default. It
  copies every dependency into every project and invites hand edits to
  fetched code, which the root exemption in `verify_against_lock` must not
  cover. A future `tuo vendor` could offer it (Q4).
- **Under `target/`.** `cargo clean`-style cleaning would throw away the
  cache, and two projects would fetch the same commit twice.
- **Directory names derived from the URL text** (`git.example.org/util`).
  It moves URL parsing into path construction, which is where traversal bugs
  live.

### D4 — How `tdg.lock` records a git source

A new `LockedSource::Git` variant, written:

```
git+<url>?tag=<tag>#<commit>     when the manifest names a tag
git+<url>#<commit>               when the manifest names a rev
```

A complete entry for the `util` dependency from D1:

```toml
[[package]]
name = "util"
version = "0.2.0"
source = "git+https://git.example.org/util.git?tag=v0.2.0#3f1c9e0b6a2d4c8e7f5a1b0c9d8e7f6a5b4c3d2e"
checksum = "5d41402abc4b2a76b9719d911017c592ae8f0e5c0d2b6c7e8f9a0b1c2d3e4f5a"
dependencies = []
```

(The commit and checksum are illustrative.)

- For an `https://` source, `<url>` is the manifest's `git` value exactly as
  written, which is already committed and shared. It is not normalised, so the
  lock never depends on a normalisation rule that could change.
- For a `file:` source, `<url>` is `file:` followed by the repository's path
  relative to the root package, computed by `relative_to`, for example
  `git+file:../mirrors/util.git#<commit>`. That is the same rule that keeps
  `path+` sources portable.
- `?tag=` records what the manifest asked for, so a build can tell that the
  manifest and the lock still agree (D5). `#<commit>` records what it
  resolved to.
- `checksum` covers the module names and text, as today, plus the package's
  `tdg.toml` (D7).
- The parser splits on the last `#` and the first `?` after `git+`. D11
  refuses `?` and `#` in URLs, so the split is unambiguous.

**Why it stays byte-identical across machines.** Every field comes from the
committed manifest, the commit id or the content hash. A `file:` source is
spelled relative to the root package, so no absolute local path appears
either. No cache path appears,
because the cache location is a property of the machine, not the graph. No
timestamp, fetch time or git version appears. Entries stay in name order
through `Lockfile::new`, and `Lockfile::to_toml` is unchanged.

**`LOCKFILE_VERSION` stays `1`.** The file's shape does not change. Every
entry still has the same five fields, and only a new value of `source` appears.
The constant's own doc comment reserves bumps for a change to the shape. A
toolchain built before this lands that reads such a lock fails with
`LockfileError::UnknownSource`: "lockfile source `git+…` is not a recognized
source form". That is the honest message for "this toolchain cannot fetch
git".

**Rejected:**

- **Bumping to version 2.** Every committed path-only lock would then need
  rewriting, or the reader would have to accept both versions, for no change
  in shape.
- **Recording the cache path** (`git+/home/me/.cache/tuo/...`). It breaks
  byte-identity, which `relative_to` exists to protect.
- **Recording only the commit and dropping `?tag=`.** The build could not then
  tell a manifest edit (`tag = "v0.3.0"`) from an unchanged entry without
  network access.
- **Separate `url`/`commit` lock fields.** It changes the file's shape, and so
  forces the version bump, for the same information.

### D5 — Offline behaviour

The lock is the authority. `build`, `run`, `test`, `check` and `verify` never
re-resolve a tag. For each git dependency they compare the manifest entry with
the lock entry, then look in the cache:

| Situation | Network | Result |
|---|---|---|
| Lock agrees with the manifest and `<cache>/git/src/<url-key>/<name>-<commit>` exists | none | builds from the cache |
| Lock agrees, the commit is in the bare repository but not extracted | none | extracts from `db/`, then builds |
| Lock agrees, the commit is not in the cache | fetches that exact commit | builds, or the fetch error below |
| The dependency has no lock entry (first resolution) | fetches, resolves the tag | writes the new entry |
| The manifest entry differs from the lock (`git`, `tag` or `rev` changed) | none | error: run `tuo update <name>` |

A new `--offline` flag on the package commands forbids every fetch. A cache
miss under `--offline`, or a failed fetch, is an error naming the dependency,
its locked source and the cache directory, for example:

```
error: dependency `util` (git+https://git.example.org/util.git?tag=v0.2.0#3f1c9e0b…) is not in the cache at /home/me/.cache/tuo
  --offline forbids fetching; run the same command without --offline to fetch it
```

A failed fetch adds git's own stderr below that line. There is no fallback: a
missing commit never falls back to another commit already in the cache, and a
tag is never re-resolved because the locked commit is unreachable.

**The manifest/lock mismatch is an error, not a silent update.** A build that
changed which commit it compiles because someone edited `tdg.toml` would make
the lock describe something other than what was built. The user runs
`tuo update <name>` (D6) to move the lock deliberately.

**Rejected:**

- **Re-resolving tags on every build** (always online). It makes builds depend
  on the network and on a mutable tag.
- **Using whatever is in the cache when the network is down.** It turns the
  lock into a suggestion.

### D6 — `tuo add` and `tuo update`

```
tuo add <name> --path <dir>                     [--manifest <dir>]   (unchanged)
tuo add <name> --git <url> --tag <tag>          [--manifest <dir>]
tuo add <name> --git <url> --rev <commit>       [--manifest <dir>]
tuo update <name>                               [--manifest <dir>]
```

- `--path` and `--git` are mutually exclusive, and one is required. Today
  `--path` is simply required; it becomes one of two members of a required
  clap argument group. `--tag` and `--rev` are mutually exclusive, require
  `--git`, and one of them is required with it.
- `tuo add` validates the name, URL, tag or rev with the same functions the
  manifest parser uses (D11), fetches, checks that the fetched manifest's name
  equals `<name>`, writes the entry through a new `add_git_dependency` next to
  `add_path_dependency`, and rewrites the lock. Adding an identical entry is a
  no-op success. A different existing entry is the existing
  `EditError::AlreadyPresent`, as for paths.
- `tuo update <name>` re-resolves one git dependency from the manifest: it
  fetches the tag again, records the new commit and checksum, and rewrites the
  lock. It is the only command that moves a locked commit. For a path
  dependency it only re-resolves, as `tuo add` does today.
- `tuo remove` is unchanged. It does not delete anything from the cache.

**Rejected:**

- **`tuo add <url>`, inferring the name from the fetched manifest.** The name
  check is what catches a URL that points at the wrong package. Inferring the
  name skips it.
- **A single positional source (`tuo add util git+https://…`).** It makes the
  user type the lock's wire form, and it puts a URL where clap would also
  accept an option, which D11 wants to avoid.
- **`--branch`.** For the reason given in D1.

### D7 — Refusing drifted bytes

For a git package, the checksum is taken over **the same module names and
text as today, plus the package's manifest**. It is `checksum_of` over the
`ModuleSource` list that `load_modules` reads from the extracted directory,
with one extra leading entry: the name `<name>/tdg.toml` and the manifest's
exact bytes, in the same NUL-separated framing.

The manifest has to be covered because it carries the package's dependency
edges. Without it, a cached `tdg.toml` edited to add a dependency would pass
the drift check, and the new dependency would then be fetched and locked as a
first resolution (D5) without anyone reviewing it. With it, any change to the
manifest is drift, and the sentence in D11 holds: only bytes that hash to the
locked checksum are compiled or followed.

Path packages keep today's checksum, which covers modules only. Changing it
would make every committed path-only lock fail as drift. A path package's
`tdg.toml` is therefore not covered today, and this ADR does not change that.
Path packages are the user's own files, so a manifest edit there is an edit
the user made. Covering them too is Q8. As a result, a git package and a path
package with identical sources have different checksums. That is harmless,
because a checksum is only ever compared against the same package's lock
entry.

`verify_against_lock` changes in one way, and keeps one behaviour:

1. For a git package, the locked source and the resolved source must be equal
   before the checksums are compared. Equal sources with different checksums
   are drift: `ResolveError::ChecksumMismatch`, exactly as today. Unequal
   sources never reach this function, because the lock-agreement check of D5
   has already refused the build.
2. A package the lock does not list is still skipped, for git as for path. A
   git package with no lock entry is a first resolution (D5): it is fetched
   and locked, which is the trust-on-first-use step D11 describes, and from
   then on it is held to that entry.

Drift is a hard error. The build stops, the lock is not rewritten, and the
cache entry is not replaced. The message says which package drifted, the
locked and actual checksums, and the cache directory. The user decides: delete
the cache entry and build again, which re-extracts the same commit and passes
if only the cache was damaged, or run `tuo update <name>` if the upstream tag
really changed. A fresh extraction that still does not match means the
repository's bytes for that commit differ from what was locked. It is an
error too, never an automatic lock update.

The root exemption is unchanged. A git package is never the root.

**Rejected:**

- **Hashing the fetched archive.** `git archive` output, and any tarball a host
  serves, varies with the git version and the compression settings. The same
  commit would hash differently on two machines, breaking byte-identity.
- **Trusting the git commit id alone.** A SHA-1 commit id is not a
  collision-resistant identity for untrusted content. It also covers files the
  compiler never reads, so it says nothing more about what was compiled. The
  commit id names the bytes, and the SHA-256 checksum verifies them.
- **Hashing every file in the commit's tree.** It would add files the compiler
  never reads, such as a README, so an unrelated edit upstream would show up
  as drift. The extraction is exactly the manifest and the modules (D3), and
  those are exactly what the checksum covers.
- **Modules only, as for path packages.** It leaves the dependency edges
  unverified, as described above.

### D8 — The fetching seam

A new module, `tuo_package::fetch`, invokes the host `git` binary through
`std::process::Command`. It is standard library only, so `tuo-package` still
depends on no tuonelang stage crate, and **no Cargo dependency is added**.
`resolve` takes a `&dyn Fetch` trait object, with a `GitFetcher` that runs
`git` and a `NoFetch` that implements `--offline`, so unit tests can inject a
fake.

The commands, each argument its own `Command::arg`:

```
git init --quiet --bare <cache>/git/db/<url-key>.git
git --git-dir=<db> fetch --quiet --no-tags -- <url> +refs/tags/<tag>:refs/tags/<tag>  (tag)
git --git-dir=<db> fetch --quiet --no-tags -- <url> <commit>                         (rev)
git --git-dir=<db> rev-parse --verify --end-of-options <ref>^{commit}
git --git-dir=<db> ls-tree -r -z --full-tree <commit>
git --git-dir=<db> cat-file --batch                                               (blobs on stdin)
```

`<url>` is the validated `https://` URL, or, for a `file:` source, the
absolute repository path it resolved to. It is always a single argument after
`--`. The tag refspec starts with `+`, so `tuo update` can follow a tag that
moved upstream. The bare repository's copy of the tag is only a fetch target,
and what a build compiles is still decided by the commit in the lock.

Fetching a bare commit by `rev` needs the server to allow fetch-by-commit-id.
Most hosts allow it over git's protocol v2, but not every self-hosted server
does. When a server refuses, the fetch fails with the D5 error, and git's
stderr says the server would not serve that object. There is no fallback to
cloning everything, and the user can switch to a `tag`.

`git` never writes a working tree. `fetch.rs` reads the `ls-tree` listing,
keeps `tdg.toml` and the `.tuo` blobs under the manifest's module root,
validates each path (D11), reads the blobs through one `cat-file --batch`
process, and writes the files itself into the staging directory. That makes
`tuo-package`, not git, the only thing that creates files in the cache.

Every invocation clears the environment down to `PATH` and `HOME` and sets
`GIT_TERMINAL_PROMPT=0`, `GIT_CONFIG_NOSYSTEM=1`, `GIT_CONFIG_GLOBAL=/dev/null`
and `-c protocol.allow=never -c protocol.https.allow=always`. A `file:`
source adds `-c protocol.file.allow=always` to that one invocation only. Each
`fetch` runs under a wall-clock timeout (Q7), and when the timeout expires the
process is killed and the fetch is the D5 error. User and system git
configuration cannot then
add helpers, hooks or transports. HTTPS credentials are therefore unavailable,
so private repositories are an open question (Q3).

The module stays in `tuo-package` rather than the CLI, unlike `cc`, because
the code that validates names, URLs and tree paths and the code that turns
them into `git` arguments and file writes must be reviewed together. Splitting
them across two crates is how a validation step gets skipped.

**Rejected:**

- **`curl` and a tarball** (as `bench.rs` uses `curl`). It needs a gzip and tar
  decoder, which means a new dependency or another hand-rolled format, and it
  gives the attacker a whole archive format to play with. It also fixes the
  transport to one host's archive URL scheme.
- **`libgit2` (`git2`) or `gix`.** New Cargo dependencies, which this project
  does not take for this, and a large amount of native or third-party code in
  the trusted path.
- **`git clone` plus `git checkout` into the cache.** Git would create the
  files, including symlinks and submodule placeholders, under rules
  `tuo-package` does not control.
- **The fetcher in `tuo-cli`, injected like the linker.** For the review reason
  above.

### D9 — Tests never reach the internet

- **Unit tests** in `tuo-package` drive `resolve` with a fake `Fetch` that
  serves trees from memory. That covers source conflicts, lock agreement,
  drift and offline misses, with no process and no network.
- **Integration tests** build a **local git repository fixture**: `git init`
  in a fresh directory under the test's `TMPDIR`, commits made with fixed
  `GIT_AUTHOR_DATE`, `GIT_COMMITTER_DATE`, name and email so the commit ids are
  the same on every run, and dependencies spelled as relative `file:`
  sources (D1), so the fixture's locks are byte-identical wherever the test
  runs.
  `TUO_CACHE_DIR` points at a per-test directory. They cover a cold fetch, a
  warm build that starts no `git` process, a tag moved upstream (the build
  keeps the locked commit and `tuo update` moves it), a tampered cache file
  (`ChecksumMismatch`), and every hostile-input case in D11.
- **A loopback listener in the style of `fake_endpoint`** binds
  `127.0.0.1:0` and records whether it was connected to. It proves the
  refusals happen before any network use: an `http://` URL, an `ext::` URL, a
  URL starting with `-`, and `--offline` with a cold cache must all fail with
  the listener never contacted.
- Tests use a unique directory per test, never fixed names under the system
  temp directory, because the package tests already share `TMPDIR` with
  others.
- If `git` is missing from the machine, the integration tests fail with a
  message saying so. They are not skipped silently.

**Rejected:**

- **Tests against a public host.** They are flaky and slow, and the gate has no
  network.
- **A smart-HTTP git server in the test.** It needs `git http-backend` or a
  reimplementation of the protocol, for no coverage the `file:` fixture lacks.

### D10 — Benchmark and measurement plan

The harness is an ignored integration test, `crates/tuo-cli/tests/package_bench.rs`,
run with `cargo test --release -p tuo-cli --test package_bench -- --ignored`.
It cannot live in `tuo-bench`, because `tuo-bench` and `tuo-package` are both
layer 110. It generates a graph of N packages (N = 1, 10, 50), each with 20
modules of 200 lines, once as path dependencies and once as `file:` git
dependencies with the same sources.

| Scenario | Measures | Baseline |
|---|---|---|
| `path-resolve` | today's `resolve` + `verify_against_lock` on the path graph | the baseline for the others |
| `git-cold-fetch` | empty cache to written lock | `path-resolve` (shows the fetch cost) |
| `git-warm-resolve` | cache and lock present, `tuo build` up to codegen | `path-resolve`; target within 1.2× |
| `git-warm-spawns` | `git` processes started by a warm resolve | must be **0**, a deterministic count like the incremental query counts |
| `verify-lock` | checksum time per MiB of sources | the same over a path graph; must be equal |
| `offline-miss` | time to the `--offline` error | must be below 50 ms (no network wait) |

Timings are the median of 10 runs. The spawn count is exact. Results go in a
new `benchmarks/package/README.md`, with the commit, the machine and the
`git --version`, in the table style of `benchmarks/compiler/README.md`. Each
stage that changes resolution re-runs the table.

**Rejected:**

- **Wall-clock against a real hosted repository.** It measures the network,
  not the code.

### D11 — Security considerations

**What is trusted.**

- The **lock's checksum** is the trust anchor. Once a git dependency is
  locked, only bytes that hash to the locked SHA-256 are compiled or followed.
  The checksum covers the package's modules and its `tdg.toml` (D7), so
  neither its code nor its dependency edges can change without a
  `ChecksumMismatch`. Path packages are different: their checksum covers
  modules only, as today, so a path package's own `tdg.toml` stays outside
  the lock (Q8).
- The **first fetch is trust on first use.** `tuo add`, `tuo update` and a
  first resolution with no lock entry (D5) accept whatever the URL serves and
  lock it. The user reviews that change like any
  other diff to `tdg.lock`. This ADR does not add signatures (Q5).
- The **transport** is HTTPS through git, with the system's certificate store.
  It protects the first fetch from a network attacker. It is not relied on
  after that. A `file:` source has no transport. It reads a repository on the
  user's own disk, which is trusted exactly as much as a `path` dependency is,
  and D1 accepts it only from manifests that are already on that disk.
- The **host `git` binary** is trusted as much as `cc` is: it is the user's own
  tool. Its configuration is not trusted (D8).
- **Fetched sources are not trusted.** They are compiled like any other
  tuonelang code. No build script, hook or command from a dependency ever runs,
  because the package format has no such thing.

**What is validated, and where.** Every check runs before a value reaches
`git` or a path. The same validators back the manifest parser, the lock parser
and `tuo add`, so the lock cannot carry a value the manifest would refuse.

- **Package names.** `PackageName` (`[a-z][a-z0-9_]*`), unchanged. It is the
  only user text used in a cache path.
- **URLs.** They must start with `https://` or `file:`. They are refused if
  they contain whitespace, control characters, `"`, `\`, `?`, `#` or `::`
  (git's `ext::` and `fd::` remote-helper syntax). A URL can never start with
  `-`, because the scheme check comes first, and it is also passed after `--`.
  `http://`, `git://`, `ssh://`, scp-style `host:path`, absolute `file:///`
  and every other scheme are refused (Q3). A `file:` source must be a
  relative path, and it is refused in any manifest fetched from a git
  package (D1). The URL never becomes a path component (D3).
- **Tags.** `[A-Za-z0-9._/-]+`, not starting with `-`, `/` or `.`, with no
  `..`, no `//`, no `@{` and not ending in `/` or `.lock`. That is a subset of
  `git check-ref-format`, checked in Rust before `git` sees it.
- **Revs.** 40 or 64 lowercase hex digits, nothing else.
- **Tree entries.** From `ls-tree -z`, only mode `100644` and `100755` blobs
  are extracted. The rules below apply to every entry that is extracted or
  read, which means the top-level `tdg.toml` as well as everything under the
  module root. A `tdg.toml` entry, or an entry under the module root, of mode
  `120000` (symlink) or `160000` (submodule) is an error, not skipped, so a
  package cannot depend on a file that silently disappears. Each path is split on `/` and refused if
  it is absolute, empty, has a `.` or `..` component, a component containing
  `\`, NUL or a control character, or a component starting with `-`. It is
  then joined onto the staging directory one validated component at a time,
  and the result must still start with the staging directory.
- **Writes.** Files are created with `create_new`, so an existing file or a
  symlink planted in the staging directory is an error. On a case-insensitive
  or normalising filesystem (macOS, Windows), two entries that differ only in
  case or Unicode normalisation would land on one file. `fetch.rs` refuses
  such a pair by name before writing, comparing the case-folded and
  NFC-normalised spellings, so the error is deliberate rather than a side
  effect of `create_new`. The staging directory
  is created fresh with a random name. Extracted files are made read-only.
- **No shell.** Every process is `Command::new("git")` with separate
  arguments. There is no `sh -c` and no string interpolation into a command
  line. The only argument that can come from a dependency's own files is the
  URL of a transitive git dependency, read from a fetched `tdg.toml`. It goes
  through the same URL validator, and it is passed as one argument after
  `--`.
- **Resource limits.** A blob larger than 16 MiB, or a package larger than
  256 MiB in total, is refused when it is extracted. The `git fetch` into
  `db/` comes before extraction, and git offers no size cap on a fetch. So it
  is bounded only by the fetch timeout (D8), and a hostile repository can use
  disk in `db/` until that timeout expires. This ADR accepts that and records
  it in Q7.

**What a checksum mismatch does.** It is a hard error (D7). There is no
fallback to another commit or cache entry, no automatic lock update and no
"continue anyway" flag. The build stops and the lock is left as it was.

**Rejected:**

- **Allowing `http://`.** It lets a network attacker choose the first fetch's
  bytes, which is exactly the fetch the lock then trusts.
- **Skipping symlinks quietly.** A dependency would compile differently from
  what its author tested, with no message.

### D12 — Staging

Each stage is one small pull request with its own tests. No stage advertises a
source the resolver cannot fetch, so the manifest refusal stays until Stage B.

- **Stage A — the fetch module, unreachable.** `tuo_package::fetch`: the
  validators of D11, the cache layout and atomic staging of D3, `GitFetcher`,
  `NoFetch` and the `Fetch` trait, and the local repository and loopback
  fixtures of D9. Nothing in the manifest, lock or CLI changes. Docs: none,
  because no behaviour is visible. Module doc comments only.
- **Stage B — git dependencies resolve and verify.** `DependencySource::Git`,
  `LockedSource::Git` and its wire form (D4), the walk through fetched
  packages, `ResolveError::SourceConflict` (D2), the lock-agreement check and
  the two `verify_against_lock` changes (D5, D7). Path dependencies inside a
  git package are refused in this stage (Q2). `non_path_dependency_is_rejected`
  is replaced by tests of the new refusals. Docs, in the same PR: the package
  convention in `CLAUDE.md`, the "v0 supports only path" sentences in the
  `manifest.rs`, `lockfile.rs`, `resolve.rs` and `lib.rs` doc comments,
  `REFERENCE.md` §Packages (its example and the `# v0: local path deps only`
  comment), `ARCHITECTURE.md` if it describes resolution, and the
  `ManifestError::UnsupportedDependency` message.
- **Stage C — the CLI.** `tuo add --git --tag/--rev`, `add_git_dependency`,
  `tuo update`, `--offline` and the cache-miss message (D5, D6), with CLI
  integration tests. Docs: the `Command::Add` help text in `cli.rs`, the
  lifecycle line in `REFERENCE.md` §Packages, and `CLAUDE.md`.
  `tuonelang-cheat-sheet.txt` and `tuo cheatsheet` do not mention packages
  today. If the brief has gained a package section by then, it is regenerated
  in this stage.
- **Stage D — measurement.** `package_bench.rs` and
  `benchmarks/package/README.md` with the first table (D10). It can land with
  Stage C. The `git-warm-spawns = 0` row becomes a normal, non-ignored test.

A registry, private repositories and path dependencies inside git packages
each need a decision first (Open questions) and are not stages of this ADR.

## Open questions

These are the author's to decide before Stage A starts.

- **Q1 — Registry.** Is git-only the right first step, with a registry left to
  a later ADR? Or should this ADR also reserve a spelling now, without
  accepting it?
- **Q2 — Path dependencies inside a git package.** A monorepo with several
  packages needs `path` entries that stay inside the same commit. Allow them,
  confined to the repository and recorded relative to it, or keep refusing
  them?
- **Q3 — Private repositories and `ssh://`.** Clearing git's configuration
  (D8) also removes credential helpers. Should `ssh://` and the user's
  credential helpers be allowed, at the cost of letting user configuration
  back into the trusted path?
- **Q4 — Vendoring.** Is a `tuo vendor` command, which copies locked sources
  into the project for fully offline builds, wanted?
- **Q5 — Beyond trust on first use.** Is the lock checksum enough, or should a
  later stage verify signed tags or commits?
- **Q6 — The cache default.** Is `$XDG_CACHE_HOME/tuo` then `~/.cache/tuo`
  right on macOS too, or should macOS use `~/Library/Caches/tuo`? Is an
  environment variable enough, or is a `--cache-dir` flag wanted too?
- **Q7 — Limits.** Are 16 MiB per file and 256 MiB per package the right
  limits? What should the fetch timeout be? 300 seconds is the proposed
  default. Is a timeout enough to bound the bare repository, or is a size
  check on `db/` after each fetch wanted too?
- **Q8 — Path manifests in the checksum.** Should a later change also cover a
  path package's `tdg.toml` in its checksum, accepting that every committed
  lock then reports drift once and has to be regenerated?
- **Q9 — Trust on first use in a plain build.** A build fetches and locks a
  git dependency that has no lock entry (D5). Should `build`, `run` and `test`
  refuse an unlocked git dependency instead, and leave the first fetch to
  `tuo add` and `tuo update`?

## Consequences

- **Until this ADR is accepted and its stages land, nothing changes.** v0
  still refuses every non-`path` dependency with "v0 supports only `path`
  dependencies". `LOCKFILE_VERSION` stays `1`, `tuo add` still takes only
  `--path`, and `CLAUDE.md`, `REFERENCE.md` and the cheat sheet still describe
  path dependencies only.
- Once Stage B lands, a package can depend on code from any HTTPS git host,
  with a lock that is still byte-identical across machines and a drift check
  that works the same way for git and path packages.
- Builds become network-dependent only for a dependency that is not yet in the
  cache. `--offline` and the lock make that explicit, and a warm build starts
  no process.
- `tuo-package` gains its first process spawn. It stays free of stage crates
  and Cargo dependencies, but it now depends on a `git` binary at run time for
  git dependencies, as `tuo build` depends on `cc`.
- The cache is shared and grows without bound. A `tuo cache clean` command is
  follow-up work, not part of this ADR.
- The one-source-per-name rule means two dependencies that want different
  commits of a shared package cannot be combined until their authors agree.
  That is stricter than Cargo, and it is the price of having no version
  algebra.

## What this ADR does not propose

- **A package registry**, a publishing command or a namespace policy.
- **Version ranges** or any interpretation of `[package].version`.
- **Build scripts, hooks** or any code a dependency runs at build time.
- **A new Cargo dependency** of any kind.
