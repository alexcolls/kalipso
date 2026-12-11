//! Integration tests: the built kalipso-cli as a whole process, in a pseudo-terminal, with a fake
//! HOME and `claude`, and these tests standing in for Claude Code on the IDE socket. Nothing
//! reaches the network. Run with `cargo test --test integration`.

mod cli;
mod ide;
mod session;
mod support;
mod welcome;
