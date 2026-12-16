# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

Redis Manager: a desktop Redis client in Rust + GPUI, modeled on AnotherRedisDesktopManager. Single binary crate.

## Commands

**See [`docs/claude/commands.md`](docs/claude/commands.md)** — build, run, unit tests, the read-only Redis tests, release.

## Architecture

**See [`docs/claude/architect.md`](docs/claude/architect.md)** — how `main.rs` state, `redis_client`, `commands`, `connections` and `key_tree` fit together.

## Safety

**See [`docs/claude/safety.md`](docs/claude/safety.md)** — the shared lab Redis, what tests may touch, blocked commands.

## Project structure

The tree of folders and files is the `## Project structure` section of [`README.md`](README.md); update it with every layout change.
