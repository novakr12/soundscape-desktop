.PHONY: check check-desktop check-native fmt lint test run-desktop run-native

check: fmt lint test

fmt:
	cargo fmt --all -- --check

lint:
	cargo clippy --workspace --all-targets --locked -- -D warnings

test:
	cargo test --workspace --locked

check-desktop:
	cargo clippy -p soundscape-desktop -p soundscape-window --all-targets --locked -- -D warnings
	cargo test -p soundscape-desktop -p soundscape-window --locked

check-native:
	cargo clippy -p soundscape-native --all-targets --locked -- -D warnings
	cargo test -p soundscape-native --locked

run-desktop:
	cargo build -p soundscape-window
	cargo run -p soundscape-desktop

run-native:
	cargo run -p soundscape-native
