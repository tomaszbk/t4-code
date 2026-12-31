import { expect, it } from "vite-plus/test";

import catalog from "./catalog.json" with { type: "json" };
import { DEFAULT_SPEECH_MODEL_ID, getSpeechModel, SPEECH_MODELS } from "./model.ts";

it("offers Parakeet Ultra as the sole canonical speech model", () => {
  const ids = new Set(SPEECH_MODELS.map((model) => model.id));
  expect(ids).toEqual(new Set(catalog.models.map((model) => model.id)));
  expect(ids).toEqual(new Set(["handy-computer/parakeet-ultra-gguf"]));
  expect(getSpeechModel(DEFAULT_SPEECH_MODEL_ID)?.id).toBe("handy-computer/parakeet-ultra-gguf");
  for (const id of [
    "parakeet-unified-en-0.6b",
    "canary-1b",
    "granite-speech-5.0-470m-turboctc-nc",
    "lang-id-voxlingua107-ecapa",
    "silero-vad-v6.2",
    "diar_streaming_sortformer_4spk-v2.1",
  ]) {
    expect(getSpeechModel(`handy-computer/${id}-gguf`)).toBeUndefined();
  }
});
