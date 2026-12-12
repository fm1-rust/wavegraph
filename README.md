# wavegraph.org

Open the [FM-1 emulator](https://wavegraph.org/fm1/). It boots on page load.
Press **Space** or click **PLAY** for the factory arrangement. Playing the
panel also enables sound if the browser initially blocks it.

The [TB-303 listening tour](https://wavegraph.org/learn/303/) follows Saw
and Square from the oscillator to the jack. Its page, circuit diagrams,
scope traces, and recordings live with `instruments/wavegraph-303` on
`main`. The Pages build publishes that revision's rustdoc beside the
tour. Changes to the instrument source or tour assets trigger a rebuild.

The [Pages workflow](.github/workflows/pages.yml) publishes on pushes to
`gh-pages` and after the [firmware release workflow](https://github.com/wavegraph-audio/wavegraph/blob/main/.github/workflows/release-fm1.yml)
verifies a release. It downloads the highest stable FM-1 release from GitHub,
verifies the raw image's attestation, and packages the image and its manifest
with the site. The emulator fetches both from wavegraph.org on startup.
The site includes the signed bundle for v0.1.7, the last image built in
`fm1-rust/wavegraph`. Later releases use the new repository's attestations.
Set the repository's Pages publishing source to **GitHub Actions** to enable
artifact deployments.

For a local preview, run `.github/scripts/fetch-firmware.sh` from the repository
root with an authenticated GitHub CLI, Bash, jq and GNU sort. Then serve the
checkout with a static HTTP server and open `/fm1/`.

The web core and panel come from [fm1-emu 736aded](https://github.com/joakimeriksson/fm1-emu/tree/736aded65c8e2e9d652cf595fca248734483a877).
The worker places the application at XIP offset `0x120` and boots it at
`0x02000120`. Audio and controls stay in the browser.
