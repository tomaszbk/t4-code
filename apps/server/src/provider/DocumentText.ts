import * as Context from "effect/Context";
import * as Effect from "effect/Effect";
import * as FileSystem from "effect/FileSystem";
import * as Layer from "effect/Layer";
import * as Option from "effect/Option";
import type { ChatAttachment } from "@t3tools/contracts/chatAttachment";
import { extractedTextPath, hasVersionedText } from "../attachmentPaths.ts";
import { attachmentFileExtension, resolveAttachmentPath } from "../attachmentStore.ts";
import * as ServerConfig from "../config.ts";

export const resolveExtractedTextPath = Effect.fn("DocumentText.resolveExtractedTextPath")(
  function* (path: string) {
    if (!hasVersionedText(attachmentFileExtension(path))) return;
    const fs = yield* FileSystem.FileSystem;
    const sidecar = extractedTextPath(path);
    return yield* fs.exists(sidecar).pipe(
      Effect.map((exists) => (exists ? sidecar : undefined)),
      Effect.orElseSucceed(() => undefined),
    );
  },
);

export class DocumentText extends Context.Service<
  DocumentText,
  {
    readonly ensure: (path: string) => Effect.Effect<string | undefined>;
  }
>()("t3/provider/DocumentText") {}

export const makeAttachmentTextPreparer = Effect.fn("DocumentText.makeAttachmentTextPreparer")(
  function* () {
    const storage = yield* Effect.all({
      config: Effect.serviceOption(ServerConfig.ServerConfig),
      documents: Effect.serviceOption(DocumentText),
    }).pipe(Effect.map(Option.all));
    return (attachments: readonly ChatAttachment[]) => {
      if (Option.isNone(storage)) return Effect.void;
      const { config, documents } = storage.value;
      return Effect.forEach(
        attachments,
        (attachment) => {
          if (
            attachment.type !== "file" ||
            !hasVersionedText(attachmentFileExtension(attachment.name))
          ) {
            return Effect.void;
          }
          const path = resolveAttachmentPath({ attachmentsDir: config.attachmentsDir, attachment });
          return path ? documents.ensure(path) : Effect.void;
        },
        { discard: true },
      );
    };
  },
);

// Office files are not converted here: agents read them themselves. Text that an earlier server
// already extracted still goes with its attachment.
const make = Effect.gen(function* () {
  const fs = yield* FileSystem.FileSystem;
  return DocumentText.of({
    ensure: Effect.fn("DocumentText.ensure")((path: string) =>
      resolveExtractedTextPath(path).pipe(Effect.provideService(FileSystem.FileSystem, fs)),
    ),
  });
});

export const layer = Layer.effect(DocumentText, make);
