# Use the project-local Rust toolchain (kept in ../.tools, outside the repo), if present.
# Usage, from the repo root:  . ./.envrc.sh
V6_TOOLS="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")/.." 2>/dev/null && pwd)/.tools"
[ -d "$V6_TOOLS" ] || V6_TOOLS="$(pwd)/../.tools"
if [ -d "$V6_TOOLS/rustup" ]; then
  export CARGO_HOME="$V6_TOOLS/cargo"
  export RUSTUP_HOME="$V6_TOOLS/rustup"
  export PATH="$CARGO_HOME/bin:$PATH"
fi
# GitHub CLI: use the copy already on this Mac, if present.
V6_GH="$HOME/Documents/agy/github-cli/gh_2.106.0_macOS_arm64/bin"
[ -x "$V6_GH/gh" ] && export PATH="$V6_GH:$PATH"
true
