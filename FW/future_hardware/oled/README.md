# OLED display driver (parked, not compiled)

SSD1306 I2C driver and UI drawing code for a future hardware revision with a screen.
`display.c` implements the API in `../../src/display.h`; the active build uses `display_stub.c` instead.
To re-enable: set `OASIS_HAS_DISPLAY 1` in `src/oasis_config.h`, and in `src/CMakeLists.txt` swap `display_stub.c` for these sources.
Add `"../future_hardware/oled"` to `INCLUDE_DIRS` (and list the files by that path); `display.h` stays in `src/`.
