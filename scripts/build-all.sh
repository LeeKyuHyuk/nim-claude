#!/usr/bin/env bash
# Local release builder for nim-claude: builds every target this machine can
# produce, checking prerequisites per target and skipping with install
# instructions when a toolchain piece is missing. Mirrors the target set of
# .github/workflows/release.yml.
#
# Targets on a macOS host:
#   macos-arm64/x64     aarch64/x86_64-apple-darwin (x64 is a cross-compile)
#   macos-universal     aarch64 + x86_64, merged with lipo
#   windows-x64/arm64   *-pc-windows-gnu (mingw-w64 provides both linkers)
#   linux-x64/arm64     musl targets (fully static, no glibc) via
#                       cargo-zigbuild (zig) or cross (Docker)
#
# Output: dist/nim-claude-<name>/<binary>
#
# Prerequisite cheatsheet:
#   brew install mingw-w64              # Windows targets (both arches)
#   brew install zig cargo-zigbuild     # Linux targets (preferred)
#   # ...or: cargo install cross        # Linux targets (needs Docker running)
set -uo pipefail

cd "$(dirname "$0")/.."

DIST="dist"
mkdir -p "$DIST"

built=()
skipped=()
failed=()

note() { printf '\n==> %s\n' "$*"; }
have() { command -v "$1" >/dev/null 2>&1; }

record() { # record <built|skipped|failed> <label>
  case "$1" in
    built) built+=("$2") ;;
    skipped) skipped+=("$2") ;;
    failed) failed+=("$2") ;;
  esac
}

install_target() { # install_target <rust-target>
  rustup target list --installed | grep -qx "$1" || rustup target add "$1"
}

copy_binary() { # copy_binary <src> <name> <binary-name>
  local out="$DIST/$2"
  mkdir -p "$out"
  cp "$1" "$out/$3"
}

# --- macOS separate arches -----------------------------------------------------
build_macos_target() { # build_macos_target <label> <rust-target>
  local label="$1" target="$2"
  note "macOS $label ($target)"
  if ! install_target "$target"; then
    record skipped "macos-$label (cannot add Rust target $target)"
    return
  fi
  if ! cargo build --release --target "$target"; then
    record failed "macos-$label"
    return
  fi
  copy_binary "target/$target/release/nim-claude" "nim-claude-macos-$label" "nim-claude"
  record built "macos-$label"
}

# --- macOS universal (aarch64 + x86_64 merged with lipo) ----------------------
build_macos_universal() {
  note "macOS universal (aarch64 + x86_64)"
  for target in aarch64-apple-darwin x86_64-apple-darwin; do
    if ! install_target "$target"; then
      record skipped "macos-universal (cannot add Rust target $target)"
      return
    fi
  done
  if ! cargo build --release --target aarch64-apple-darwin ||
    ! cargo build --release --target x86_64-apple-darwin; then
    record failed "macos-universal"
    return
  fi
  mkdir -p "$DIST/nim-claude-macos-universal"
  if ! lipo -create \
    target/aarch64-apple-darwin/release/nim-claude \
    target/x86_64-apple-darwin/release/nim-claude \
    -output "$DIST/nim-claude-macos-universal/nim-claude"; then
    record failed "macos-universal (lipo)"
    return
  fi
  record built "macos-universal"
}

# --- Windows (gnu toolchain via mingw-w64) ------------------------------------
# CI builds the msvc targets instead; the gnu targets are the practical way to
# cross-compile Windows binaries from macOS.
build_windows() { # build_windows <label> <rust-target> <linker> <install-hint>
  local label="$1" target="$2" linker="$3" hint="$4"
  note "$label ($target)"
  if ! have "$linker"; then
    record skipped "$label ($hint)"
    return
  fi
  if ! install_target "$target"; then
    record skipped "$label (cannot add Rust target $target)"
    return
  fi
  # macOS ships bash 3.2, which lacks ${var^^}; use tr for portability.
  local linker_var="CARGO_TARGET_$(printf '%s' "$target" | tr 'a-z-' 'A-Z_')_LINKER=$linker"
  if ! env "$linker_var" cargo build --release --target "$target"; then
    record failed "$label"
    return
  fi
  copy_binary "target/$target/release/nim-claude.exe" "nim-claude-$label" "nim-claude.exe"
  record built "$label"
}

# --- Linux (musl targets → fully static binaries, no glibc needed) -----------
# Prefer cargo-zigbuild (lightweight, no containers); fall back to cross
# (Docker-based). Skip with instructions when neither is usable.
linux_builder() { # echoes "zigbuild" | "cross" | "none"
  if have cargo-zigbuild && have zig; then
    echo zigbuild
  elif have cross && docker info >/dev/null 2>&1; then
    echo cross
  else
    echo none
  fi
}

build_linux() { # build_linux <label> <rust-target>
  local label="$1" target="$2"
  note "$label ($target)"
  local builder
  builder="$(linux_builder)"
  case "$builder" in
    none)
      record skipped "$label (install zig + cargo-zigbuild: brew install zig cargo-zigbuild — or cross + Docker: cargo install cross)"
      return
      ;;
    zigbuild)
      install_target "$target" || { record skipped "$label (cannot add Rust target $target)"; return; }
      if ! cargo zigbuild --release --target "$target"; then
        record failed "$label"
        return
      fi
      ;;
    cross)
      install_target "$target" || { record skipped "$label (cannot add Rust target $target)"; return; }
      if ! cross build --release --target "$target"; then
        record failed "$label"
        return
      fi
      ;;
  esac
  copy_binary "target/$target/release/nim-claude" "nim-claude-$label" "nim-claude"
  record built "$label"
}

# --- Run all targets -----------------------------------------------------------
build_macos_target "arm64" "aarch64-apple-darwin"
build_macos_target "x64" "x86_64-apple-darwin"
build_macos_universal
build_windows "windows-x64" "x86_64-pc-windows-gnu" "x86_64-w64-mingw32-gcc" \
  "missing x86_64-w64-mingw32-gcc — brew install mingw-w64"
# Homebrew's mingw-w64 formula ships no aarch64 toolchain on macOS, so the
# ARM64 Windows binary can only come from CI (msvc target on Windows runners).
build_windows "windows-arm64" "aarch64-pc-windows-gnu" "aarch64-w64-mingw32-gcc" \
  "no aarch64 mingw toolchain on macOS (Homebrew mingw-w64 is x86_64-only) — use CI instead"
build_linux "linux-x64" "x86_64-unknown-linux-musl"
build_linux "linux-arm64" "aarch64-unknown-linux-musl"

# --- Summary --------------------------------------------------------------------
note "Summary"
printf 'built:   %s\n' "${built[*]:-none}"
printf 'skipped: %s\n' "${skipped[*]:-none}"
printf 'failed:  %s\n' "${failed[*]:-none}"

if [ "${#built[@]}" -eq 0 ]; then
  printf '\nNo target was built — see the skip reasons above.\n'
  exit 1
fi
printf '\nBinaries are in %s/\n' "$DIST"
