# WaveGraph FM-1

Back up your FM-1 before changing firmware. Installing this package replaces the sequencer bank with all 80 factory clips. The versioned `.fwsc` contains the updater, instrument and sounds. Use M-Flasher or the [Firmware Hub browser installer](https://thefirmwarehub.com/firmware/wavegraphfm1/) when this release is listed. Hub updates from a running WaveGraph require the USB-enabled FM-1 revision (CHIP_ID 0x6f01). Save your work before starting an update. An unsuccessful loader handoff restarts the instrument.

The versioned `.bin` is the raw image for the [browser emulator](https://wavegraph.org/fm1/). For controls and sample credits, see the firmware guide in the tagged source.

## Update loader and boot area

The Felucca loader is MPL-2.0. Its complete source is the [pinned Felucca BSP](https://github.com/hugelton/felucca-bsp/tree/1469240242ff4bd7a5d8b0fe4ea910cb3c894daa) with the [fm1-cli 0.2.3 loader patch](https://github.com/fm1-rust/fm1-rust/blob/c7ca320a36bb0e4c50cc504a0248ad83213f1cbc/fm1-cli/src/package/hub/loader.patch). The release includes LICENSE-MPL and the V15 boot area's NOTICE and LICENSE-APACHE.
