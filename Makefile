CARGO ?= cargo
PYTHON ?= python3
PREFIX ?= $(HOME)/.local
TARGET_DIR ?= $(if $(CARGO_TARGET_DIR),$(CARGO_TARGET_DIR),target)

.PHONY: all release debug test fmt clippy check pty doctor install clean
all: release
release:
	$(CARGO) build --workspace --release --locked
debug:
	$(CARGO) build --workspace --locked
test:
	$(CARGO) test --workspace --locked
fmt:
	$(CARGO) fmt --all -- --check
clippy:
	$(CARGO) clippy --workspace --all-targets --locked -- -D warnings
check: fmt clippy test
pty: debug
	$(PYTHON) tests/scripts/pty_smoke.py --binary "$(TARGET_DIR)/debug/typing"
doctor: debug
	"$(TARGET_DIR)/debug/typing" doctor
install: release
	PREFIX="$(PREFIX)" ./install.sh --no-build
clean:
	$(CARGO) clean
