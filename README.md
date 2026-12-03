# Uberleaf

A LaTeX editor for macOS that typesets as you type and works on your Overleaf projects.

- Its own pdfTeX engine, translated from Knuth's and Hàn Thế Thành's WEB sources to Rust, runs inside the app. It saves its state after every page, so an edit re-typesets only from the page you changed, usually in tens of milliseconds. Long documents show their first pages while the rest is still being typeset.
- No TeX installation needed: packages and fonts come from TeX Live 2023 and are downloaded the first time a document uses them, into `~/Library/Caches/app.uberleaf/texmf`. A TeX Live in `/usr/local/texlive` is used first when there is one.
- Log in to Overleaf in the app, browse your projects and open any of them.
- Export the PDF with ⌘S, or drag the export button into Finder or Mail.

## Building

Needs Rust and Node.

```sh
cd app
npm install
npx tauri build --debug --bundles app
```

The engine is regenerated from the WEB sources with `engine/build-pdftex.sh`.

## Releasing

```sh
app/scripts/release.sh
```

builds `Uberleaf.app` and a `.dmg`. Without a signing identity they are signed ad hoc and run only on the Mac that built them. To ship them to other Macs you need an Apple Developer Program membership and:

- a **Developer ID Application** certificate in your login keychain, named in `APPLE_SIGNING_IDENTITY`, for example `"Developer ID Application: Jane Doe (AB12CD34EF)"` (`security find-identity -v -p codesigning` lists yours);
- for notarization, either `APPLE_ID`, an app-specific `APPLE_PASSWORD` and `APPLE_TEAM_ID`, or an App Store Connect API key in `APPLE_API_ISSUER`, `APPLE_API_KEY` and `APPLE_API_KEY_PATH`.

`UNIVERSAL=1` builds one app for both Apple silicon and Intel Macs.

## Licence

GPL-3.0-or-later. The WEB sources in `vendor/` keep their own licences.
