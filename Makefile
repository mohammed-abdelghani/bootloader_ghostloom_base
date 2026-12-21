# GhostLoom developer entry points.
# `make demo` is the one-command proof: guest writes → rollback → data
# returns, all inside QEMU (see README "Demo").

DEMO_BOARD ?= qemu-virt-aarch64

.PHONY: demo demo-docker

demo:
	cargo xtask demo --board $(DEMO_BOARD)

demo-docker:
	docker build -f docker/demo.Dockerfile -t ghostloom-demo .
	docker run --rm ghostloom-demo
