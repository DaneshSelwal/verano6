# Use the project-local Rust toolchain (kept in ../.tools, outside the repo).
# Usage, from the repo root:  . ./.envrc.sh
V6_TOOLS="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")/.." 2>/dev/null && pwd)/.tools"
[ -d "$V6_TOOLS" ] || V6_TOOLS="$(pwd)/../.tools"
export CARGO_HOME="$V6_TOOLS/cargo"
export RUSTUP_HOME="$V6_TOOLS/rustup"
export PATH="$CARGO_HOME/bin:$PATH"
