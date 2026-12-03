# Uberleaf

A LaTeX editor for macOS that typesets as you type and works on your Overleaf projects.

- Its own pdfTeX engine, translated from Knuth's and Hàn Thế Thành's WEB sources to Rust, runs inside the app. It saves its state after every page, so an edit re-typesets only from the page you changed, usually in tens of milliseconds.
- Log in to Overleaf in the app, browse your projects and open any of them.

## Building

Needs Rust, Node and a TeX Live installation (for packages and fonts).

```sh
cd app
npm install
npx tauri build --debug --bundles app
```

The engine is regenerated from the WEB sources with `engine/build-pdftex.sh`.

## Licence

GPL-3.0-or-later. The WEB sources in `vendor/` keep their own licences.
