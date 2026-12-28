# YiboKit

[简体中文](README.md) | English

YiboKit is a Windows productivity toolkit. Expand frequently used text, remap keys and connect to a self-hosted NAS to sync settings and transfer content across devices.

## Features

- **FlowMind**: manage dictionaries and find entries by trigger or replacement text.
- **FlowKeys and FlowRules**: customize key mappings and application rules.
- **FlowSync**: sync and transfer text, images and files between devices.
- **FlowProbe**: test third-party APIs directly from the desktop and configure local forwarding.

## Downloads and deployment

- [GitHub Releases](https://github.com/datouluobo/YiboKit/releases): Windows x64 installers and server artifacts.
- [Server guide](server/README.md) · [NAS deployment](docs/NAS部署指南.md) · [Feature summary](docs/features_summary.md)

## Repository layout

- `core/`: shared Rust library
- `desktop/`: Tauri and React desktop app
- `server/`: Go server and Docker deployment files
- `docs/`: product, deployment and historical engineering documents
