# Local dictation (development candidate)

V1 used sherpa-onnx native speech recognition, push-to-talk and a recent-dictations history. V2 now has a local desktop/browser chat composer adapter for the same maintained offline engine family, without a Go supervisor, model API or Redis dependency. This is not yet full V1 parity: automatic pinned model setup/warming, pause-segment streaming, terminal and mobile gateway dictation, V1 history migration and live microphone/native device qualification remain open.

## Configure

Install a trusted **sherpa-onnx-offline** 1.13.8 executable from the official sherpa-onnx distribution and a compatible offline transducer model (encoder, decoder, joiner and tokens). Review provenance/license and checksums. This application does not silently download an executable or model. The exact local model may differ from V1; no model weights are redistributed in the package.

Set these absolute paths in the controller's launch environment, using your actual installed files:

```sh
export GOBLINS_SPEECH_EXECUTABLE=/absolute/path/to/sherpa-onnx-offline
export GOBLINS_SPEECH_ENCODER=/absolute/path/to/encoder.onnx
export GOBLINS_SPEECH_DECODER=/absolute/path/to/decoder.onnx
export GOBLINS_SPEECH_JOINER=/absolute/path/to/joiner.onnx
export GOBLINS_SPEECH_TOKENS=/absolute/path/to/tokens.txt
```

Start Home and open a chat. Speech history shows configuration status. The mic button starts/stops a recording; hold Ctrl+Shift+Space in the message box for push-to-talk. Review the inserted draft before sending. Use Speech history to copy, insert or delete earlier transcripts. The last 100 entries per project are retained in the private SQLite state and survive controller restart. Unconfigured or unsupported clients show a clear setup/error message.

The local controller accepts only bounded 16 kHz mono PCM WAV, runs one explicitly configured trusted executable at a time with one CPU thread and a 90-second timeout, and discards temporary audio after recognition. It does not inherit provider credentials, invoke a shell, send audio to an external API, or expose these endpoints through the paired mobile gateway. Abrupt process termination can leave private scratch files in speech-tmp; remove them only while the controller is stopped. History is not agent context. Filesystem containment for the trusted local speech binary and model, memory admission, native WebView microphone consent and real model qualification are not established by fixture tests.

Upstream contract: [sherpa-onnx-offline v1.13.8](https://github.com/k2-fsa/sherpa-onnx/blob/v1.13.8/sherpa-onnx/csrc/sherpa-onnx-offline.cc). V1 reference: internal/supervisor/dictation.go and frontend/src/recent-dictations.tsx.
