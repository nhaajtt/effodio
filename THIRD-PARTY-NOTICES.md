# Third-party notices

Effodio includes or builds on the work below.

## DigUp

The image sizing (`crates/embed/src/sizing.rs`), the llama.cpp patch (`scripts/llama-no-logits.patch`), the
reference vectors and their inputs (`crates/embed/tests/reference`) and the approach to ranking come from
DigUp, https://github.com/ARahim3/DigUp

```
MIT License

Copyright (c) 2026 Abdur Rahim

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

## llama.cpp

https://github.com/ggml-org/llama.cpp, linked as shared libraries.

```
MIT License

Copyright (c) 2023-2026 The ggml authors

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

## EmbeddingGemma 2

The model is downloaded by the app from https://huggingface.co/ggml-org/embeddinggemma-2-GGUF and is not part of
this repository. It is by Google DeepMind; see its model card for its license and terms of use.
Gemma is a trademark of Google LLC.

## BIP-39 word list

The seed phrase check in Exposed uses the English word list of BIP-39 (https://github.com/bitcoin/bips/blob/master/bip-0039/english.txt,
2048 words, SHA-256 2f5eed53a4727b4bf8880d8f3f199efc90e58503646d9ff8eff3a2ed3b24dbda), published under the BSD 2-clause
license of the BIPs repository. The list is only looked words up in; no wallet code is included.

## Rust and JavaScript libraries

Tauri, rusqlite and SQLite, image, pdf-extract, zip, quick-xml, rayon, half, blake3, notify, ureq, windows-rs and
the others listed in `Cargo.lock` and `app/package-lock.json` are used under their own licenses (MIT, Apache 2.0,
or similar). SQLite is in the public domain.
tract (the runtime the face models run on) is by Sonos, under MIT or Apache 2.0.

## SQLCipher and AWS-LC

The index is encrypted with SQLCipher (https://www.zetetic.net/sqlcipher/, BSD-3-Clause, Copyright Zetetic LLC),
built into the program from the `sqlcipher-src` crate. SQLCipher encrypts with AWS-LC (https://github.com/aws/aws-lc,
Apache-2.0 or ISC, with parts of BoringSSL and OpenSSL under their own licenses, which stay in the AWS-LC sources) through
the `aws-lc-sqlcipher` crate (MIT and BSD-3-Clause). Files Effodio keeps besides the index use ChaCha20-Poly1305 (the
`chacha20poly1305` crate) and, for the passphrase of an export, Argon2id (the `argon2` crate), both under MIT or
Apache 2.0. SQLCipher is a registered trademark of Zetetic LLC; Effodio is not affiliated with it.

## Models and programs fetched on request

None of these is part of this repository or of the installer; the app downloads each one only when its feature
is turned on, from the address given.

- **Whisper (small)**, for the words spoken in recordings: https://huggingface.co/ggerganov/whisper.cpp. The model
  is by OpenAI (MIT); it runs on whisper.cpp by Georgi Gerganov and contributors (MIT),
  https://github.com/ggml-org/whisper.cpp
- **Silero VAD v5.1.2**, which finds where speech is so that silence and music are not turned into words:
  https://huggingface.co/ggml-org/whisper-vad (revision 9ffd54a1e1ee413ddf265af9913beaf518d1639b, 885,098 bytes,
  MIT). The model is by the Silero Team (https://github.com/snakers4/silero-vad); the ggml conversion is by ggml-org.
- **YuNet** (finding faces, MIT) and **SFace** (telling them apart, Apache 2.0), from the OpenCV model zoo:
  https://huggingface.co/opencv/face_detection_yunet and https://huggingface.co/opencv/face_recognition_sface
- **FFmpeg**, to read videos and recordings, when the computer has none: the "essentials" build by Gyan Doshi,
  https://github.com/GyanD/codexffmpeg, under the GPL v3. https://ffmpeg.org

## Typefaces

Geologica (Monokrom) is used by the app and the website under the SIL Open Font License 1.1; the license text is beside the
font files.
