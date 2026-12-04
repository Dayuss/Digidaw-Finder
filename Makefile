# Digidaw Finder — build & run helper (workspace Cargo, app GUI macOS).
# Pemakaian: make <target>   (lihat `make help`)

CARGO ?= cargo
PKG := digidaw-finder-app
BIN := digidaw-finder

# Argumen tambahan untuk `make run`, mis. make run ARGS="--foo"
ARGS ?=

.DEFAULT_GOAL := all
.PHONY: all build release run run-release qa test check clippy fmt fmt-check clean help

all: build

## build        — build binary debug (target/debug/digidaw-finder)
build:
	$(CARGO) build -p $(PKG) --bin $(BIN)

## release      — build binary rilis (target/release/digidaw-finder)
release:
	$(CARGO) build --release -p $(PKG) --bin $(BIN)

## run          — build lalu jalankan aplikasi (mode normal)
run:
	$(CARGO) run -p $(PKG) --bin $(BIN) -- $(ARGS)

## run-release  — jalankan build rilis
run-release:
	$(CARGO) run --release -p $(PKG) --bin $(BIN) -- $(ARGS)

## qa           — jalankan mode QA (DIGIDAW_FINDER_VIEW=1, jendela tidak merebut fokus)
qa:
	DIGIDAW_FINDER_VIEW=1 $(CARGO) run -p $(PKG) --bin $(BIN) -- $(ARGS)

## test         — jalankan seluruh test workspace
test:
	$(CARGO) test --workspace

## check        — cek kompilasi semua target workspace
check:
	$(CARGO) check --workspace --all-targets

## clippy       — lint workspace (deny warnings)
clippy:
	$(CARGO) clippy --workspace --all-targets -- -D warnings

## fmt          — format seluruh workspace
fmt:
	$(CARGO) fmt --all

## fmt-check    — cek format tanpa mengubah file
fmt-check:
	$(CARGO) fmt --all -- --check

## clean        — hapus artefak build
clean:
	$(CARGO) clean

## help         — tampilkan daftar target
help:
	@awk '/^## / {sub(/^## /, ""); print}' $(MAKEFILE_LIST)
