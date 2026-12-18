---
name: rust-coding-conventions
description: Rust coding conventions to follow when writing or reviewing Rust code in this project. Covers formatting, coding for correctness, dependency usage, PR/commit structuring, and naming. Based on the rustc-dev-guide "Coding conventions" chapter; use whenever Rust source files are created or modified.
---

<!--
Source: https://raw.githubusercontent.com/rust-lang/rustc-dev-guide/main/src/conventions.md
Reference: https://github.com/rust-lang/rustc-dev-guide (commit 1f4bdd6)
NOTE: The source document is the rustc-dev-guide's conventions chapter, which is
written for the rust-lang/rust compiler repository. Tooling that exists only in
that repository (`./x fmt`, the `tidy` script, pinned rustfmt/clang-format/ruff
versions) does NOT exist in this project; this skill keeps all of its rules and
maps each piece of rustc-specific tooling to the equivalent command for this
project (cargo fmt / cargo clippy / cargo test). rustc-internals-only items
(C++/LLVM glue formatting, `'tcx` lifetime, `tcx`/`krate` naming) are kept for
completeness and marked as rustc-specific where relevant.
-->

# Rust Coding Conventions

This document covers [formatting](#formatting), [coding for correctness](#coding-for-correctness),
[using crates from crates.io](#using-crates-from-cratesio), and tips on
[structuring commits/PRs for easy review](#how-to-structure-your-pr).

## Formatting

The Rust standard coding style is defined by the [fmt-rfcs] guidelines and
enforced by [`rustfmt`].

**In this project** (equivalent of the rustc-dev-guide's `./x fmt` advice):
formatting is done with stable `rustfmt` via:

```console
cargo fmt --all
```

It is a good habit to run `cargo fmt --all` before every commit, as this
reduces conflicts later.

Formatting is also checked by clippy in this project:

```console
cargo clippy --all-targets -- -D warnings
```

Run `cargo clippy --all-targets -- -D warnings` (equivalent of the `tidy`
check) to verify formatting and lints in isolation before committing.

> **Note: Formatting and test suites**
>
> (rustc-specific) In the rust-lang/rust repository, most Rust source files
> under `tests/` are not formatted, for reasons such as whitespace
> sensitivity, the nature of snapshot tests, and location-sensitive comments.
> The `ignore` entries in <https://github.com/rust-lang/rust/blob/main/rustfmt.toml>
> list which test files are not formatted. This project has no such exclusion
> list yet; if one is introduced, it belongs in this project's `rustfmt.toml`.

(rustc-specific) If you want to use format-on-save in your editor while working
on the rust-lang/rust repository, the pinned version of `rustfmt` is built
under `build/<target>/stage0/bin/rustfmt`. **In this project**, your editor's
stable `rustfmt` integration is fine.

[fmt-rfcs]: https://github.com/rust-dev-tools/fmt-rfcs
[`rustfmt`]: https://github.com/rust-lang/rustfmt

### Formatting C++ code

(rustc-specific — does not apply to this project, kept for completeness)

The rustc compiler contains some C++ code for interfacing with parts of LLVM
that don't have a stable C API. When modifying that code, the rust-lang/rust
repository formats it with:

```console
./x test tidy --extra-checks cpp:fmt --bless
```

This uses a pinned version of `clang-format`, to avoid relying on the local
environment. This project contains no C++ code, so this rule is not applicable.

### Formatting and linting Python code

(rustc-specific — does not apply to this project, kept for completeness)

The Rust repository contains quite a lot of Python code. They try to keep it
both linted and formatted by the [ruff] tool. When modifying Python code in
the rust-lang/rust repository:

```console
# Format
./x test tidy --extra-checks py:fmt --bless
# Lint
./x test tidy --extra-checks py:lint
```

These use a pinned version of `ruff`, to avoid relying on the local
environment. This project contains no Python code, so this rule is not
applicable.

[ruff]: https://github.com/astral-sh/ruff

### Copyright notice

In the past, files began with a copyright and license notice. Please **omit**
this notice for new files licensed under the standard terms (MIT OR
Apache-2.0). All copyright notices should be gone; if you come across one,
remove it.

### Line length

Lines should be at most 100 characters. It's even better if you can keep
things to 80.

Sometimes, and particularly for tests, it can be necessary to exempt yourself
from this limit. (rustc-specific) In the rust-lang/rust repository you would
add a comment towards the top of the file like so:

```rust
// ignore-tidy-linelength
```

In this project, prefer reformatting the code instead; `rustfmt` handles line
widths via `rustfmt.toml` (`max_width`), which is the project-appropriate
equivalent.

### Tabs vs spaces

Prefer 4-space indents. (This matches default `rustfmt` behavior, which is
what this project formats with.)

## Coding for correctness

Beyond formatting, there are a few other tips that are worth following.

### Prefer exhaustive matches

Using `_` in a match is convenient, but it means that when new variants are
added to the enum, they may not get handled correctly. Ask yourself: if a new
variant were added to this enum, what's the chance that it would want to use
the `_` code, versus having some other treatment? Unless the answer is "low",
then prefer an exhaustive match.

The same advice applies to `if let` and `while let`, which are effectively
tests for a single variant.

### Use "TODO" comments for things you don't want to forget

As a useful tool to yourself, you can insert a `// TODO` comment for something
that you want to get back to before you land your PR:

```rust,ignore
fn do_something() {
    if something_else {
        unimplemented!(); // TODO write this
    }
}
```

(rustc-specific) In the rust-lang/rust repository, the `tidy` script reports
an error for a `// TODO` comment, so such code cannot land until the TODO is
fixed (or removed). **In this project**, there is no equivalent automated
check yet, so review your own diffs for leftover `// TODO` comments before
committing.

This can also be useful in a PR as a way to signal from one commit that you
are leaving a bug that a later commit will fix:

```rust,ignore
if foo {
    return true; // TODO wrong, but will be fixed in a later commit
}
```

If you want to leave a note in the codebase, use `// FIXME` instead.

### Follow the style of surrounding code

Use existing helpers and avoid duplicating logic or validation.

### Avoid duplicated sources of truth

Trying to keep data in sync between two different places is a code smell.

### Use types to enforce invariants

When practical, [make invalid states unrepresentable], [not just checked at
construction time].

[make invalid states unrepresentable]: https://kentcdodds.com/blog/make-impossible-states-impossible
[not just checked at construction time]: https://lexi-lambda.github.io/blog/2020/11/01/names-are-not-type-safety/

### Write useful comments

Write comments that say *why* you have done a thing, not *what* you have
done. It's ok to go into detail about non-obvious bugs.

See also: [MIT Communication Lab, "Coding and Comment Style"](https://mitcommlab.mit.edu/broad/commkit/coding-and-comment-style/).

### Preserve existing behavior

Consider platform differences and error cases. Look for relevant tests that
exercise the edge cases.

### Work in small steps

Work in small, independently testable steps. Run the relevant tests after
every meaningful change, so you know where you first went wrong.

**In this project**, "run the relevant tests" means:

```console
cargo test
```

and, because this project targets both the host and WebAssembly, at minimum:

```console
cargo check --target wasm32-unknown-unknown
```

## Using crates from crates.io

**In this project**, do NOT add new dependencies without the user's explicit
approval (see the Prohibitions section of [CLAUDE.md](../../../CLAUDE.md)).
When a dependency is approved, prefer well-maintained crates and keep the
dependency tree minimal.

(rustc-specific, kept for completeness) In the rust-lang/rust repository,
crates.io dependencies are governed by the
[crates.io dependencies section](https://github.com/rust-lang/rustc-dev-guide/blob/main/src/crates-io.md)
of the rustc-dev-guide, which this skill is derived from.

## How to structure your PR

How you prepare the commits in your PR can make a big difference for the
reviewer. Here are some tips.

**Isolate "pure refactorings" into their own commit.** For example, if you
rename a method, then put that rename into its own commit, along with the
renames of all the uses.

**More commits is usually better.** If you are doing a large change, it's
almost always better to break it up into smaller steps that can be
[independently understood]. The one thing to be aware of is that if you
introduce some code following one strategy, then change it dramatically
(versus adding to it) in a later commit, that 'back-and-forth' can be
confusing.

[independently understood]: https://github.blog/developer-skills/github/write-better-commits-build-better-projects/#%EF%B8%8F-resize-and-stabilize-the-commits

**Format liberally.** While only the final commit of a PR must be correctly
formatted, it is both easier to review and less noisy to format each commit
individually (with `cargo fmt --all` in this project; `./x fmt` in
rust-lang/rust).

**No merges.** Do not allow merge commits into the history. If you get a merge
conflict, rebase instead via a command like `git rebase --interactive <remote>/main`.
(rustc-specific detail: in rust-lang/rust this is enforced except for commits
made by bors.)

**Individual commits do not have to build (but it's nice).** Intermediate
commits are not required to build successfully — bisecting at the PR level is
what matters. However, if you *can* make individual commits build, that is
always helpful.

## Naming conventions

Apart from normal Rust style/naming conventions, there are also some specific
to the compiler (rustc-specific, kept for completeness):

- `cx` tends to be short for "context" and is often used as a suffix. For
  example, `tcx` is a common name for the Typing Context.

- `'tcx` is used as the lifetime name for the Typing Context.

- Because `crate` is a keyword, if you need a variable to represent something
  crate-related, often the spelling is changed to `krate`.
