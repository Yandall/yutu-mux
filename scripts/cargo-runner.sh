#!/bin/sh
# Cargo's runner for this repo on Unix (`.cargo/config.toml`): every
# `cargo run` / `cargo test` binary starts through here. `cargo run`
# builds only the binary it runs, so before starting the app this
# builds the Sign in with Google window (`yutu-mux-login`) beside it,
# with the same profile. Anything else (tests, the helper itself)
# starts unchanged.
set -e
case "$(basename -- "$1")" in
    yutu-mux)
        profile=""
        case "$1" in
            */release/yutu-mux) profile="--release" ;;
        esac
        # A failed helper build never blocks the app: Settings just
        # hides the sign-in button and cookie-file import still works.
        # shellcheck disable=SC2086
        cargo build --quiet $profile --bin yutu-mux-login \
            || echo "warning: the sign-in window (yutu-mux-login) did not build; Sign in with Google is hidden" >&2
        ;;
esac
exec "$@"
