# Third-party notices

Wallpaper Hub is licensed under MIT (see `LICENSE`). This file records third-party source files and Rust crates included in, or linked into, the project. It is an inventory, not a legal opinion.

## Vendored source files

### waywallen protobuf definitions

Files: `crates/wallpaper-hub/proto/control.proto`, `crates/wallpaper-hub/proto/filter.proto`

These files are vendored from the [waywallen](https://github.com/hypengw/waywallen)
project. They provide the wallpaper-entry / filter data model used by the wrapper;
no waywallen protocol endpoint is used. Changes from upstream: none.

```text
MIT License

Copyright (c) 2026 hypengw

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

### COSMIC protocol descriptions

Files: `crates/we-native/protocols/*.xml`

These are Wayland protocol descriptions published by the COSMIC project. They are
used by `wayland-scanner` to understand toplevel and workspace state; no COSMIC
implementation code is vendored.

```text
Copyright © 2018 Ilia Bozhinov
Copyright © 2020 Isaac Freund
Copyright © 2024 Victoria Brekenfeld

Permission to use, copy, modify, distribute, and sell this
software and its documentation for any purpose is hereby granted
without fee, provided that the above copyright notice appear in
all copies and that both that copyright notice and this permission
notice appear in supporting documentation, and that the name of
the copyright holders not be used in advertising or publicity
pertaining to distribution of the software without specific,
written prior permission.  The copyright holders make no
representations about the suitability of this software for any
purpose.  It is provided "as is" without express or implied
warranty.

THE COPYRIGHT HOLDERS DISCLAIM ALL WARRANTIES WITH REGARD TO THIS
SOFTWARE, INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND
FITNESS, IN NO EVENT SHALL THE COPYRIGHT HOLDERS BE LIABLE FOR ANY
SPECIAL, INDIRECT OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN
AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF
THIS SOFTWARE.
```

## Rust dependency inventory

Generated from the four `Cargo.lock` files on 2026-12-12: **850 packages** (789 with a license recorded in the local cargo cache, 61 without a local license field, listed below). The list is over-inclusive: it includes platform-specific crates that are not linked on Linux.

No GPL-only or AGPL-only license was recorded for these packages. Some crates are dual-licensed; Wallpaper Hub relies on the permissive option (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode-3.0, MPL-2.0, etc.). Full license texts and copyright notices are shipped in each crate's source/upstream repository.

### Packages by license expression

#### `MIT OR Apache-2.0` (362)

- aes 0.8.4
- aes 0.9.4
- ahash 0.8.12
- allocator-api2 0.2.21
- android-activity 0.6.1
- android_system_properties 0.1.6
- anyhow 1.0.104
- arc-swap 1.9.2
- arrayvec 0.7.8
- as-raw-xcb-connection 1.0.1
- ash 0.38.0+1.3.281
- async-broadcast 0.7.2
- async-recursion 1.2.0
- async-trait 0.1.92
- base64 0.22.1
- base64 0.23.1
- basic-toml 0.1.10
- beef 0.5.2
- bitflags 2.13.2
- block-buffer 0.10.4
- block-buffer 0.12.1
- block-padding 0.3.3
- block-padding 0.4.2
- borsh 1.8.1
- bstr 1.13.1
- btoi 0.5.0
- bumpalo 3.20.3
- by_address 1.2.1
- cbc 0.1.2
- cbc 0.2.1
- cc 1.6.0
- cfg-if 1.0.5
- chacha20 0.10.2
- cipher 0.4.4
- cipher 0.5.2
- cmake 0.1.58
- cocoa 0.25.0
- cocoa-foundation 0.1.2
- core-foundation 0.10.1
- core-foundation 0.9.4
- core-foundation-sys 0.8.7
- core-graphics 0.23.2
- core-graphics-types 0.1.3
- core-graphics-types 0.2.0
- cosmic-text 0.19.0
- cpubits 0.1.1
- cpufeatures 0.2.17
- cpufeatures 0.3.1
- crc 3.4.0
- crc-catalog 2.5.0
- crc32fast 1.5.2
- crossbeam-queue 0.3.14
- crossbeam-utils 0.8.23
- crypto-common 0.1.7
- crypto-common 0.2.2
- css-color 0.2.8
- csscolorparser 0.8.4
- data-url 0.3.2
- defmt 1.1.1
- defmt-macros 1.1.1
- defmt-parser 1.0.0
- deranged 0.5.8
- digest 0.10.7
- digest 0.11.3
- dirs 6.0.0
- dirs-next 2.0.0
- dirs-sys 0.5.0
- dirs-sys-next 0.1.2
- displaydoc 0.2.7
- document-features 0.2.12
- ecb 0.2.1
- either 1.19.0
- enumflags2 0.7.12
- enumflags2_derive 0.7.12
- errno 0.3.14
- euclid 0.22.14
- fast-float2 0.2.4
- fdeflate 0.3.7
- find-msvc-tools 0.1.14
- fixedbitset 0.5.7
- flate2 1.1.10
- font-types 0.11.3
- font-types 0.12.6
- form_urlencoded 1.2.2
- futures 0.3.34
- futures-channel 0.3.34
- futures-core 0.3.34
- futures-executor 0.3.34
- futures-io 0.3.34
- futures-macro 0.3.34
- futures-sink 0.3.34
- futures-task 0.3.34
- futures-util 0.3.34
- getopts 0.2.24
- getrandom 0.2.17
- getrandom 0.3.4
- getrandom 0.4.3
- gif 0.13.3
- gif 0.14.2
- glam 0.25.0
- gpu-allocator 0.28.0
- gpu-descriptor 0.3.2
- gpu-descriptor-types 0.2.0
- half 2.7.1
- hashbrown 0.14.5
- hashbrown 0.15.5
- hashbrown 0.16.1
- hashbrown 0.17.1
- hashbrown 0.17.2
- heck 0.4.1
- hermit-abi 0.5.3
- hex 0.4.3
- hex_color 3.0.0
- hmac 0.12.1
- hmac 0.13.0
- http 1.5.0
- httparse 1.10.1
- hybrid-array 0.4.15
- idna 1.1.0
- image 0.25.10
- image-webp 0.2.4
- inout 0.1.4
- inout 0.2.6
- ipnet 2.12.3
- itertools 0.13.0
- itertools 0.14.0
- itoa 1.0.18
- jni 0.22.4
- jni-macros 0.22.4
- jni-sys 0.3.1
- jni-sys 0.4.1
- jni-sys-macros 0.4.1
- jobserver 0.1.35
- js-sys 0.3.106
- keyboard-types 0.8.3
- kurbo 0.10.4
- lazy_static 1.5.1
- libc 0.2.190
- litrs 1.0.0
- lock_api 0.4.14
- log 0.4.34
- logos 0.15.1
- logos 0.16.2
- logos-codegen 0.15.1
- logos-codegen 0.16.2
- logos-derive 0.15.1
- logos-derive 0.16.2
- lyon 1.0.19
- lyon_algorithms 1.0.21
- lyon_geom 1.0.19
- lyon_path 1.0.19
- lyon_tessellation 1.0.22
- memmap2 0.8.0
- memmap2 0.9.11
- metal 0.33.0
- mime 0.3.17
- multimap 0.10.1
- naga 28.0.0
- ndk 0.9.0
- ndk-context 0.1.1
- ndk-sys 0.6.0+11769913
- notify-types 2.1.0
- num-bigint 0.4.8
- num-conv 0.2.2
- num-integer 0.1.47
- num-iter 0.1.46
- num-traits 0.2.19
- num_threads 0.1.7
- once_cell 1.21.4
- openssl-probe 0.2.2
- ordered-stream 0.2.0
- ouroboros 0.18.5
- ouroboros_macro 0.18.5
- palette 0.7.7
- palette_derive 0.7.7
- palette_math 0.7.7
- parking_lot 0.12.5
- parking_lot_core 0.9.12
- paste 1.0.15
- pastey 0.2.3
- pbkdf2 0.12.2
- percent-encoding 2.3.2
- petgraph 0.8.3
- pin-utils 0.1.1
- piper 0.2.5
- pkg-config 0.3.34
- png 0.17.16
- png 0.18.1
- powerfmt 0.2.1
- ppv-lite86 0.2.21
- presser 0.3.1
- prettyplease 0.2.37
- proc-macro-crate 3.5.0
- proc-macro-error-attr3 3.1.1
- proc-macro-error3 3.1.1
- proc-macro2 1.0.107
- profiling 1.0.18
- prost-reflect 0.16.5
- protox 0.9.1
- protox-parse 0.9.0
- qrcode 0.13.0
- quinn 0.11.12
- quinn-proto 0.11.19
- quinn-udp 0.5.16
- quote 1.0.47
- rand 0.10.4
- rand 0.8.8
- rand 0.9.5
- rand_chacha 0.3.1
- rand_chacha 0.9.0
- rand_core 0.10.1
- rand_core 0.6.4
- rand_core 0.9.5
- rand_pcg 0.10.3
- range-alloc 0.1.5
- read-fonts 0.37.0
- read-fonts 0.41.0
- regex 1.13.1
- regex-automata 0.4.18
- regex-syntax 0.8.11
- regress 0.10.5
- renderdoc-sys 1.1.0
- reqwest 0.13.5
- ron 0.12.2
- roxmltree 0.20.0
- rsa 0.9.10
- rustc_version 0.4.1
- rustls-pki-types 1.15.1
- rustls-platform-verifier 0.7.1
- rustversion 1.0.23
- salsa20 0.10.2
- scopeguard 1.2.0
- scrypt 0.11.0
- semver 1.0.28
- serde 1.0.229
- serde_core 1.0.229
- serde_derive 1.0.229
- serde_json 1.0.151
- serde_repr 0.1.21
- sha1 0.10.7
- sha1 0.11.0
- sha2 0.10.9
- sha2 0.11.0
- shlex 2.0.1
- signal-hook-registry 1.4.8
- simdutf8 0.1.5
- siphasher 1.0.4
- skrifa 0.40.0
- skrifa 0.44.0
- smallvec 1.16.2
- smol_str 0.3.6
- socket2 0.6.5
- sptr 0.3.2
- stable_deref_trait 1.2.1
- static_assertions 1.1.0
- steamroom 0.3.0
- steamroom-client 0.3.0
- syn 2.0.119
- syn 3.0.6
- sys-locale 0.3.2
- tempfile 3.27.0
- thin-vec 0.2.20
- thiserror 1.0.69
- thiserror 2.0.21
- thiserror-impl 1.0.69
- thiserror-impl 2.0.21
- time 0.3.55
- time-core 0.1.9
- time-macros 0.2.32
- tokio-rustls 0.26.6
- toml_datetime 1.1.1+spec-1.1.0
- toml_edit 0.25.15+spec-1.1.0
- toml_edit 0.25.6+spec-1.1.0
- toml_parser 1.1.3+spec-1.1.0
- triomphe 0.1.17
- ttf-parser 0.25.1
- tungstenite 0.29.0
- typed-path 0.12.4
- typeid 1.0.3
- typenum 1.20.1
- uncased 0.9.10
- unic-langid 0.9.6
- unic-langid-impl 0.9.6
- unicase 2.10.0
- unicode-bidi 0.3.18
- unicode-script 0.5.8
- unicode-segmentation 1.13.3
- unicode-width 0.1.14
- unicode-width 0.2.2
- ureq 3.4.2
- ureq-proto 0.6.4
- url 2.5.8
- utf8-zero 0.8.1
- wasm-bindgen 0.2.129
- wasm-bindgen-futures 0.4.79
- wasm-bindgen-macro 0.2.129
- wasm-bindgen-macro-support 0.2.129
- wasm-bindgen-shared 0.2.129
- web-sys 0.3.106
- web-time 1.1.0
- weezl 0.1.12
- wgpu 28.0.0
- wgpu-core 28.0.1
- wgpu-core-deps-apple 28.0.0
- wgpu-core-deps-emscripten 28.0.0
- wgpu-core-deps-windows-linux-android 28.0.0
- wgpu-hal 28.0.1
- wgpu-types 28.0.0
- windows 0.61.3
- windows 0.62.2
- windows-collections 0.2.0
- windows-collections 0.3.2
- windows-core 0.61.2
- windows-core 0.62.2
- windows-future 0.2.1
- windows-future 0.3.2
- windows-implement 0.60.2
- windows-interface 0.59.3
- windows-link 0.1.3
- windows-link 0.2.1
- windows-numerics 0.2.0
- windows-numerics 0.3.1
- windows-result 0.3.4
- windows-result 0.4.1
- windows-strings 0.4.2
- windows-strings 0.5.1
- windows-sys 0.48.0
- windows-sys 0.52.0
- windows-sys 0.59.0
- windows-sys 0.60.2
- windows-sys 0.61.2
- windows-targets 0.48.5
- windows-targets 0.52.6
- windows-targets 0.53.5
- windows-threading 0.1.0
- windows-threading 0.2.1
- windows_aarch64_gnullvm 0.48.5
- windows_aarch64_gnullvm 0.52.6
- windows_aarch64_gnullvm 0.53.1
- windows_aarch64_msvc 0.48.5
- windows_aarch64_msvc 0.52.6
- windows_aarch64_msvc 0.53.1
- windows_i686_gnu 0.48.5
- windows_i686_gnu 0.52.6
- windows_i686_gnu 0.53.1
- windows_i686_gnullvm 0.52.6
- windows_i686_gnullvm 0.53.1
- windows_i686_msvc 0.48.5
- windows_i686_msvc 0.52.6
- windows_i686_msvc 0.53.1
- windows_x86_64_gnu 0.48.5
- windows_x86_64_gnu 0.52.6
- windows_x86_64_gnu 0.53.1
- windows_x86_64_gnullvm 0.48.5
- windows_x86_64_gnullvm 0.52.6
- windows_x86_64_gnullvm 0.53.1
- windows_x86_64_msvc 0.48.5
- windows_x86_64_msvc 0.52.6
- windows_x86_64_msvc 0.53.1
- x11rb 0.13.2
- x11rb-protocol 0.13.2
- yansi 1.0.1

#### `MIT` (167)

- aliasable 0.1.3
- android-properties 0.2.2
- ashpd 0.11.1
- ashpd 0.12.3
- block 0.1.6
- block2 0.5.1
- block2 0.6.2
- bytes 1.12.1
- calloop 0.14.5
- calloop-wayland-source 0.4.1
- cfg_aliases 0.2.2
- color_quant 1.1.0
- combine 4.6.8
- core_maths 0.1.1
- crunchy 0.2.4
- darling 0.21.3
- darling_core 0.21.3
- darling_macro 0.21.3
- dashmap 6.2.1
- data-encoding 2.11.1
- dlib 0.5.3
- drm 0.11.1
- drm-ffi 0.7.1
- drm-fourcc 2.2.0
- drm-sys 0.6.1
- endi 1.1.1
- float-cmp 0.10.0
- float-cmp 0.9.0
- float_next_after 1.0.0
- fontconfig-parser 0.5.8
- fontdb 0.23.0
- fs_extra 1.3.0
- fsevent-sys 4.1.0
- generic-array 0.14.7
- grid 1.0.1
- h2 0.4.21
- harfrust 0.5.2
- http-body 1.1.0
- http-body-util 0.1.5
- hyper 1.13.0
- hyper-util 0.1.21
- i18n-config 0.4.8
- i18n-embed 0.16.0
- i18n-embed-fl 0.10.1
- i18n-embed-impl 0.8.4
- imagesize 0.13.0
- is-docker 0.2.0
- is-wsl 0.4.0
- kqueue 1.2.1
- kqueue-sys 1.1.2
- libm 0.2.16
- libredox 0.1.25
- lilt 0.8.2
- lru 0.16.4
- lzma-rs 0.3.0
- malloc_buf 0.0.6
- memoffset 0.9.1
- mime_guess 2.0.5
- mio 1.2.4
- objc 0.2.7
- objc-foundation 0.1.1
- objc-sys 0.3.5
- objc2 0.5.3
- objc2 0.6.5
- objc2-app-kit 0.2.2
- objc2-core-data 0.2.2
- objc2-core-image 0.2.2
- objc2-encode 4.1.0
- objc2-foundation 0.2.2
- objc2-foundation 0.3.2
- objc2-metal 0.2.2
- objc2-quartz-core 0.2.2
- objc_id 0.1.1
- open 5.4.4
- orbclient 0.3.55
- ordered-float 5.5.0
- phf 0.11.3
- phf 0.13.1
- phf_generator 0.11.3
- phf_generator 0.13.1
- phf_macros 0.11.3
- phf_macros 0.13.1
- phf_shared 0.11.3
- phf_shared 0.13.1
- pico-args 0.5.0
- protoc-bin-vendored 3.3.0
- protoc-bin-vendored-linux-aarch_64 3.3.0
- protoc-bin-vendored-linux-ppcle_64 3.3.0
- protoc-bin-vendored-linux-s390_64 3.3.0
- protoc-bin-vendored-linux-x86_32 3.3.0
- protoc-bin-vendored-linux-x86_64 3.3.0
- protoc-bin-vendored-macos-aarch_64 3.3.0
- protoc-bin-vendored-macos-x86_64 3.3.0
- protoc-bin-vendored-win32 3.3.0
- pulldown-cmark 0.12.2
- pulldown-cmark-escape 0.11.0
- quick-xml 0.41.0
- redox_event 0.4.8
- redox_syscall 0.5.18
- redox_syscall 0.9.4
- redox_users 0.5.3
- rfd 0.16.0
- rgb 0.8.53
- rust-embed 8.12.0
- rust-embed-impl 8.12.0
- rust-embed-utils 8.12.0
- rustybuzz 0.20.1
- sctk-adwaita 0.11.1
- simd-adler32 0.3.10
- slab 0.4.12
- smithay-client-toolkit 0.20.0
- spin 0.9.9
- strict-num 0.1.1
- strsim 0.11.1
- synstructure 0.13.2
- synstructure 0.14.0
- taffy 0.9.2
- tap 1.0.1
- tokio 1.53.2
- tokio-macros 2.7.2
- tokio-stream 0.1.19
- tokio-tungstenite 0.29.0
- tokio-util 0.7.20
- tower 0.5.3
- tower-http 0.6.11
- tower-layer 0.3.3
- tower-service 0.3.3
- tracing 0.1.44
- tracing-attributes 0.1.31
- tracing-core 0.1.36
- try-lock 0.2.5
- uds_windows 1.2.1
- urlencoding 2.1.3
- want 0.3.2
- wasmtimer 0.4.3
- wayland-backend 0.3.17
- wayland-client 0.31.15
- wayland-csd-frame 0.3.0
- wayland-cursor 0.31.14
- wayland-protocols 0.32.13
- wayland-protocols-experimental 20250721.0.1
- wayland-protocols-misc 0.3.12
- wayland-protocols-plasma 0.3.12
- wayland-protocols-wlr 0.3.12
- wayland-scanner 0.31.11
- wayland-server 0.31.14
- wayland-sys 0.31.11
- winnow 1.0.4
- x11-dl 2.21.0
- xcursor 0.3.11
- xkbcommon 0.7.0
- xkbcommon 0.8.0
- xkbcommon-dl 0.4.2
- xml-rs 0.8.29
- xmlwriter 0.1.0
- zbus 5.19.0
- zbus-lockstep 0.5.2
- zbus-lockstep-macros 0.5.2
- zbus_macros 5.19.0
- zbus_names 4.3.4
- zbus_xml 5.2.1
- zcheapstr 1.1.0
- zip 8.6.0
- zmij 1.0.23
- zvariant 5.15.0
- zvariant_derive 5.15.0
- zvariant_utils 4.2.0

#### `Apache-2.0 OR MIT` (71)

- async-channel 2.5.0
- async-executor 1.14.0
- async-io 2.6.0
- async-lock 3.4.2
- async-process 2.5.0
- async-signal 0.2.14
- async-task 4.7.1
- atomic-waker 1.1.2
- atspi 0.29.0
- atspi-common 0.13.0
- atspi-proxies 0.13.0
- auto_enums 0.8.10
- autocfg 1.5.1
- base64ct 1.8.3
- bit-set 0.8.0
- bit-vec 0.8.0
- blocking 1.7.0
- cmov 0.5.4
- concurrent-queue 2.5.0
- const-oid 0.10.2
- const-oid 0.9.6
- ctor 0.10.1
- ctutils 0.4.8
- der 0.7.10
- derive_utils 0.16.0
- dtor 0.8.1
- equivalent 1.0.2
- event-listener 5.4.2
- event-listener-strategy 0.5.4
- fastrand 2.5.0
- find-crate 0.6.3
- fluent 0.17.0
- fluent-bundle 0.16.0
- fluent-langneg 0.13.1
- fluent-syntax 0.12.0
- futures-lite 2.6.1
- idna_adapter 1.2.2
- indexmap 2.14.2
- intl-memoizer 0.5.3
- known-folders 1.4.2
- kurbo 0.11.3
- linebender_resource_handle 0.1.1
- multiversion_no_op 1.0.0
- parking 2.2.1
- pem-rfc7468 0.7.0
- pin-project 1.1.13
- pin-project-internal 1.1.13
- pin-project-lite 0.2.17
- pkcs1 0.7.5
- pkcs5 0.7.1
- pkcs8 0.10.2
- polling 3.11.0
- portable-atomic 1.15.0
- portable-atomic-util 0.2.8
- resvg 0.45.1
- rustc-hash 2.1.3
- signature 2.2.0
- simd_cesu8 1.2.0
- simplecss 0.2.2
- spki 0.7.3
- svgtypes 0.15.3
- swash 0.2.10
- usvg 0.45.1
- utf16_iter 1.0.5
- utf8_iter 1.0.4
- uuid 1.27.0
- write16 1.0.0
- xdg 3.0.0
- yazi 0.2.1
- zeno 0.3.3
- zeroize 1.9.1

#### `Unicode-3.0` (35)

- icu_collections 1.5.0
- icu_collections 2.3.0
- icu_locale_core 2.3.0
- icu_locid 1.5.0
- icu_locid_transform 1.5.0
- icu_locid_transform_data 1.5.1
- icu_normalizer 1.5.0
- icu_normalizer 2.3.0
- icu_normalizer_data 1.5.1
- icu_normalizer_data 2.3.0
- icu_properties 1.5.1
- icu_properties 2.3.0
- icu_properties_data 1.5.1
- icu_properties_data 2.3.0
- icu_provider 1.5.0
- icu_provider 2.3.1
- icu_provider_macros 1.5.0
- litemap 0.7.5
- litemap 0.8.3
- potential_utf 0.1.6
- tinystr 0.7.6
- tinystr 0.8.4
- writeable 0.5.5
- writeable 0.6.4
- yoke 0.7.5
- yoke 0.8.3
- yoke-derive 0.7.5
- yoke-derive 0.8.4
- zerofrom 0.1.8
- zerofrom-derive 0.1.8
- zerotrie 0.2.5
- zerovec 0.10.4
- zerovec 0.11.8
- zerovec-derive 0.10.4
- zerovec-derive 0.11.6

#### `MIT/Apache-2.0` (30)

- bitflags 1.3.2
- core_detect 1.0.0
- derive_setters 0.1.9
- downcast-rs 1.2.1
- etagere 0.2.15
- foreign-types 0.5.0
- foreign-types-macros 0.2.4
- foreign-types-shared 0.3.1
- guillotiere 0.6.2
- ident_case 1.0.1
- khronos-egl 6.0.0
- num-bigint-dig 0.8.6
- plain 0.2.3
- proc-macro2-diagnostics 0.10.1
- quick-error 2.0.1
- rangemap 1.8.0
- rootcause 0.12.1
- rootcause-internals 0.12.1
- scoped-tls 1.0.1
- svg_fmt 0.4.5
- toml 0.5.11
- type-map 0.5.1
- unicode-bidi-mirroring 0.4.0
- unicode-ccc 0.4.0
- unicode-properties 0.1.4
- unicode-vo 0.1.0
- version_check 0.9.5
- winapi 0.3.9
- winapi-i686-pc-windows-gnu 0.4.0
- winapi-x86_64-pc-windows-gnu 0.4.0

#### `Apache-2.0` (19)

- ab_glyph 0.2.32
- ab_glyph_rasterizer 0.1.10
- approx 0.5.1
- codespan-reporting 0.12.0
- gethostname 1.1.0
- gl_generator 0.14.0
- glutin_wgl_sys 0.6.1
- khronos_api 3.1.0
- miette 7.6.0
- miette-derive 7.6.0
- owned_ttf_parser 0.25.1
- prost 0.14.4
- prost-build 0.14.4
- prost-derive 0.14.4
- prost-types 0.14.4
- spirv 0.3.0+sdk-1.3.268.0
- sync_wrapper 1.0.3
- unicode-linebreak 0.1.5
- zopfli 0.8.4

#### `Unlicense OR MIT` (19)

- aho-corasick 1.1.5
- boa_ast 0.20.0
- boa_engine 0.20.0
- boa_gc 0.20.0
- boa_interner 0.20.0
- boa_macros 0.20.0
- boa_parser 0.20.0
- boa_profiler 0.20.0
- boa_string 0.20.0
- byteorder 1.5.1
- byteorder-lite 0.1.0
- jiff 0.2.38
- jiff-core 0.1.1
- jiff-static 0.2.38
- jiff-tzdb 0.1.9
- jiff-tzdb-platform 0.1.3
- memchr 2.8.3
- termcolor 1.4.1
- winapi-util 0.1.11

#### `MIT OR Apache-2.0 OR Zlib` (10)

- cursor-icon 1.2.0
- glow 0.16.0
- lru-slab 0.1.3
- raw-window-handle 0.6.2
- tiny-xlib 0.2.5
- xkeysym 0.2.1
- zune-core 0.4.12
- zune-core 0.5.3
- zune-jpeg 0.4.21
- zune-jpeg 0.5.15

#### `Zlib OR Apache-2.0 OR MIT` (9)

- bytemuck 1.25.2
- bytemuck_derive 1.12.1
- dispatch2 0.3.1
- objc2-app-kit 0.3.2
- objc2-core-foundation 0.3.2
- objc2-core-graphics 0.3.2
- objc2-core-video 0.3.2
- objc2-ui-kit 0.3.2
- tinyvec 1.13.3

#### `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` (8)

- linux-raw-sys 0.12.1
- linux-raw-sys 0.4.15
- linux-raw-sys 0.6.5
- rustix 0.38.44
- rustix 1.1.5
- wasi 0.11.1+wasi-snapshot-preview1
- wasip2 1.0.4+wasi-0.2.12
- wit-bindgen 0.57.1

#### `BSD-3-Clause` (7)

- subtle 2.6.1
- tiny-skia 0.11.4
- tiny-skia 0.12.0
- tiny-skia-path 0.11.4
- tiny-skia-path 0.12.0
- zstd 0.13.6
- zstd-safe 7.4.2

#### `ISC` (5)

- inotify 0.11.5
- inotify-sys 0.1.8
- libloading 0.8.9
- rustls-webpki 0.103.15
- untrusted 0.9.0

#### `Apache-2.0/MIT` (4)

- intl_pluralrules 7.0.2
- intrusive-collections 0.9.7
- pollster 0.4.0
- rustc-hash 1.1.0

#### `Zlib` (4)

- foldhash 0.1.5
- foldhash 0.2.0
- slotmap 1.1.1
- zlib-rs 0.6.8

#### `Apache-2.0 OR ISC OR MIT` (3)

- hyper-rustls 0.27.10
- rustls 0.23.45
- rustls-native-certs 0.8.5

#### `BSD-2-Clause` (3)

- arrayref 0.3.9
- kamadak-exif 0.6.1
- mutate_once 0.1.2

#### `CC0-1.0` (3)

- almost 0.2.0
- hexf-parse 0.2.1
- notify 8.2.0

#### `0BSD OR MIT OR Apache-2.0` (2)

- adler 1.0.2
- adler2 2.0.1

#### `BSD-2-Clause OR Apache-2.0 OR MIT` (2)

- zerocopy 0.8.61
- zerocopy-derive 0.8.61

#### `BSD-3-Clause OR Apache-2.0` (2)

- moxcms 0.8.1
- pxfm 0.1.30

#### `BSD-3-Clause OR MIT OR Apache-2.0` (2)

- num_enum 0.7.6
- num_enum_derive 0.7.6

#### `BSL-1.0` (2)

- clipboard-win 5.4.1
- error-code 3.4.0

#### `MIT OR Apache-2.0 OR LGPL-2.1-or-later` (2)

- r-efi 5.3.0
- r-efi 6.0.0

#### `MIT OR Zlib OR Apache-2.0` (2)

- miniz_oxide 0.8.9
- miniz_oxide 0.9.1

#### `Unlicense/MIT` (2)

- same-file 1.0.6
- walkdir 2.5.0

#### `(Apache-2.0 OR MIT) AND BSD-3-Clause` (1)

- encoding_rs 0.8.44

#### `(MIT OR Apache-2.0) AND Unicode-3.0` (1)

- unicode-ident 1.0.26

#### `Apache-2.0 / MIT` (1)

- fnv 1.0.7

#### `Apache-2.0 AND ISC` (1)

- ring 0.17.14

#### `Apache-2.0 OR BSL-1.0` (1)

- ryu-js 1.0.3

#### `Apache-2.0 OR GPL-2.0-only` (1)

- self_cell 1.3.0

#### `BSD-3-Clause AND BSD-2-Clause` (1)

- zstd-sys 2.2.0+zstd.1.6.0

#### `CC0-1.0 OR MIT-0 OR Apache-2.0` (1)

- dunce 1.0.5

#### `CDLA-Permissive-2.0` (1)

- webpki-roots 1.0.9

#### `ISC AND (Apache-2.0 OR ISC)` (1)

- aws-lc-rs 1.19.0

#### `ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0)` (1)

- aws-lc-sys 0.47.0

#### `MIT OR LGPL-3.0-or-later` (1)

- configparser 3.3.0

#### `MPL-2.0` (1)

- option-ext 0.2.0

#### `Unlicense` (1)

- ksni 0.3.8

### Packages without a license recorded in the local cache

Their license is recorded in the upstream repository or crate (mostly COSMIC/libcosmic, iced, accesskit and winit checkouts). Versions are pinned by the lockfiles.

- accesskit 0.22.0 — `git+https://github.com/wash2/accesskit?rev=6c20249#6c20249d3b9fd45e7002efad9f6b6171a9257912`
- accesskit_atspi_common 0.15.0 — `git+https://github.com/wash2/accesskit?rev=6c20249#6c20249d3b9fd45e7002efad9f6b6171a9257912`
- accesskit_consumer 0.32.0 — `git+https://github.com/wash2/accesskit?rev=6c20249#6c20249d3b9fd45e7002efad9f6b6171a9257912`
- accesskit_macos 0.23.0 — `git+https://github.com/wash2/accesskit?rev=6c20249#6c20249d3b9fd45e7002efad9f6b6171a9257912`
- accesskit_unix 0.18.0 — `git+https://github.com/wash2/accesskit?rev=6c20249#6c20249d3b9fd45e7002efad9f6b6171a9257912`
- accesskit_windows 0.30.0 — `git+https://github.com/wash2/accesskit?rev=6c20249#6c20249d3b9fd45e7002efad9f6b6171a9257912`
- accesskit_winit 0.30.0 — `git+https://github.com/wash2/accesskit?rev=6c20249#6c20249d3b9fd45e7002efad9f6b6171a9257912`
- apply 0.3.0 — `registry+https://github.com/rust-lang/crates.io-index`
- atomicwrites 0.4.2 — `git+https://github.com/jackpot51/rust-atomicwrites#043ab4859d53ffd3d55334685303d8df39c9f768`
- build_helpers 0.14.0 — `git+https://github.com/pop-os/libcosmic.git#60ad2cc4c33d7500aba557cd9150e6938d72d5a1`
- clipboard_macos 0.1.0 — `git+https://github.com/pop-os/window_clipboard.git?tag=sctk-0.20#f68595ee0e62fbd6589f4709b5aaa5c3c7ea5f6c`
- clipboard_wayland 0.2.2 — `git+https://github.com/pop-os/window_clipboard.git?tag=sctk-0.20#f68595ee0e62fbd6589f4709b5aaa5c3c7ea5f6c`
- clipboard_x11 0.4.2 — `git+https://github.com/pop-os/window_clipboard.git?tag=sctk-0.20#f68595ee0e62fbd6589f4709b5aaa5c3c7ea5f6c`
- cosmic-client-toolkit 0.2.0 — `git+https://github.com/pop-os/cosmic-protocols?rev=c0cff4d#c0cff4db14c37ed954983158e4055aa94c7741d9`
- cosmic-config 1.0.0 — `git+https://github.com/pop-os/libcosmic.git#60ad2cc4c33d7500aba557cd9150e6938d72d5a1`
- cosmic-config-derive 1.0.0 — `git+https://github.com/pop-os/libcosmic.git#60ad2cc4c33d7500aba557cd9150e6938d72d5a1`
- cosmic-freedesktop-icons 0.4.0 — `git+https://github.com/pop-os/freedesktop-icons#ab4c57b8e416c6af9297cb04d101889896fd9a92`
- cosmic-protocols 0.2.0 — `git+https://github.com/pop-os/cosmic-protocols?rev=c0cff4d#c0cff4db14c37ed954983158e4055aa94c7741d9`
- cosmic-settings-daemon 0.1.0 — `git+https://github.com/pop-os/dbus-settings-bindings#eed01dd3609e90e3c8cd043656734c500956c793`
- cosmic-theme 1.0.0 — `git+https://github.com/pop-os/libcosmic.git#60ad2cc4c33d7500aba557cd9150e6938d72d5a1`
- cryoglyph 0.1.0 — `git+https://github.com/iced-rs/cryoglyph.git?rev=e429a025df36ab8145708acb309080ae3deec17a#e429a025df36ab8145708acb309080ae3deec17a`
- dnd 0.1.0 — `git+https://github.com/pop-os/window_clipboard.git?tag=sctk-0.20#f68595ee0e62fbd6589f4709b5aaa5c3c7ea5f6c`
- dpi 0.1.2 — `git+https://github.com/pop-os/winit.git?rev=9567503#9567503d34130113e36b0167a2b8829c3756e429`
- iced 0.14.0 — `git+https://github.com/pop-os/libcosmic.git#60ad2cc4c33d7500aba557cd9150e6938d72d5a1`
- iced_accessibility 0.1.0 — `git+https://github.com/pop-os/libcosmic.git#60ad2cc4c33d7500aba557cd9150e6938d72d5a1`
- iced_core 0.14.0 — `git+https://github.com/pop-os/libcosmic.git#60ad2cc4c33d7500aba557cd9150e6938d72d5a1`
- iced_debug 0.14.0 — `git+https://github.com/pop-os/libcosmic.git#60ad2cc4c33d7500aba557cd9150e6938d72d5a1`
- iced_futures 0.14.0 — `git+https://github.com/pop-os/libcosmic.git#60ad2cc4c33d7500aba557cd9150e6938d72d5a1`
- iced_graphics 0.14.0 — `git+https://github.com/pop-os/libcosmic.git#60ad2cc4c33d7500aba557cd9150e6938d72d5a1`
- iced_program 0.14.0 — `git+https://github.com/pop-os/libcosmic.git#60ad2cc4c33d7500aba557cd9150e6938d72d5a1`
- iced_renderer 0.14.0 — `git+https://github.com/pop-os/libcosmic.git#60ad2cc4c33d7500aba557cd9150e6938d72d5a1`
- iced_runtime 0.14.0 — `git+https://github.com/pop-os/libcosmic.git#60ad2cc4c33d7500aba557cd9150e6938d72d5a1`
- iced_tiny_skia 0.14.0 — `git+https://github.com/pop-os/libcosmic.git#60ad2cc4c33d7500aba557cd9150e6938d72d5a1`
- iced_wgpu 0.14.0 — `git+https://github.com/pop-os/libcosmic.git#60ad2cc4c33d7500aba557cd9150e6938d72d5a1`
- iced_widget 0.14.2 — `git+https://github.com/pop-os/libcosmic.git#60ad2cc4c33d7500aba557cd9150e6938d72d5a1`
- iced_winit 0.14.0 — `git+https://github.com/pop-os/libcosmic.git#60ad2cc4c33d7500aba557cd9150e6938d72d5a1`
- libcosmic 1.0.0 — `git+https://github.com/pop-os/libcosmic.git#60ad2cc4c33d7500aba557cd9150e6938d72d5a1`
- mime 0.1.0 — `git+https://github.com/pop-os/window_clipboard.git?tag=sctk-0.20#f68595ee0e62fbd6589f4709b5aaa5c3c7ea5f6c`
- redox_users 0.4.6 — `registry+https://github.com/rust-lang/crates.io-index`
- rustls-platform-verifier-android 0.2.0 — `registry+https://github.com/rust-lang/crates.io-index`
- schannel 0.1.30 — `registry+https://github.com/rust-lang/crates.io-index`
- security-framework 3.7.0 — `registry+https://github.com/rust-lang/crates.io-index`
- security-framework-sys 2.17.0 — `registry+https://github.com/rust-lang/crates.io-index`
- smithay-clipboard 0.8.0 — `git+https://github.com/pop-os/smithay-clipboard?tag=sctk-0.20#859b02c88f45c554049a67c6ddeec1692ce0e20b`
- softbuffer 0.4.1 — `git+https://github.com/pop-os/softbuffer?tag=cosmic-4.0#c2b2c19ddb38ff17495643699f97cb1f2064a1be`
- system-configuration 0.7.0 — `registry+https://github.com/rust-lang/crates.io-index`
- system-configuration-sys 0.6.0 — `registry+https://github.com/rust-lang/crates.io-index`
- webpki-root-certs 1.0.12 — `registry+https://github.com/rust-lang/crates.io-index`
- window_clipboard 0.4.1 — `git+https://github.com/pop-os/window_clipboard.git?tag=sctk-0.20#f68595ee0e62fbd6589f4709b5aaa5c3c7ea5f6c`
- windows-registry 0.6.1 — `registry+https://github.com/rust-lang/crates.io-index`
- winit 0.31.0-beta.2 — `git+https://github.com/pop-os/winit.git?rev=9567503#9567503d34130113e36b0167a2b8829c3756e429`
- winit-android 0.31.0-beta.2 — `git+https://github.com/pop-os/winit.git?rev=9567503#9567503d34130113e36b0167a2b8829c3756e429`
- winit-appkit 0.31.0-beta.2 — `git+https://github.com/pop-os/winit.git?rev=9567503#9567503d34130113e36b0167a2b8829c3756e429`
- winit-common 0.31.0-beta.2 — `git+https://github.com/pop-os/winit.git?rev=9567503#9567503d34130113e36b0167a2b8829c3756e429`
- winit-core 0.31.0-beta.2 — `git+https://github.com/pop-os/winit.git?rev=9567503#9567503d34130113e36b0167a2b8829c3756e429`
- winit-orbital 0.31.0-beta.2 — `git+https://github.com/pop-os/winit.git?rev=9567503#9567503d34130113e36b0167a2b8829c3756e429`
- winit-uikit 0.31.0-beta.2 — `git+https://github.com/pop-os/winit.git?rev=9567503#9567503d34130113e36b0167a2b8829c3756e429`
- winit-wayland 0.31.0-beta.2 — `git+https://github.com/pop-os/winit.git?rev=9567503#9567503d34130113e36b0167a2b8829c3756e429`
- winit-web 0.31.0-beta.2 — `git+https://github.com/pop-os/winit.git?rev=9567503#9567503d34130113e36b0167a2b8829c3756e429`
- winit-win32 0.31.0-beta.2 — `git+https://github.com/pop-os/winit.git?rev=9567503#9567503d34130113e36b0167a2b8829c3756e429`
- winit-x11 0.31.0-beta.2 — `git+https://github.com/pop-os/winit.git?rev=9567503#9567503d34130113e36b0167a2b8829c3756e429`

## Artwork

The logo (`docs/assets/logo.svg`), the UI screenshot (`docs/assets/hub-ui.png`) and the trophy icon (`crates/wallpaper-hub/resources/icons/trophy.svg` and `trophy.png`) are original artwork for Wallpaper Hub, licensed under MIT. The screenshot uses synthetic gradient wallpapers; no workshop or Wallpaper Engine assets are included.

## Regenerating

After changing dependencies, run `python3 scripts/gen_third_party_notices.py` and commit the result.
