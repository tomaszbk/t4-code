import { T, useGT, Var } from "gt-react";
import { PencilIcon } from "lucide-react";
import { useEffect, useState } from "react";

import type { ComposerContextReference } from "@t3tools/client-runtime/composer-editor/inline-context-references";

import { useStableCallback } from "~/hooks/useStableCallback";
import {
  AlertDialog,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogPopup,
  AlertDialogTitle,
} from "../ui/alert-dialog";
import { Button } from "../ui/button";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import { Spinner } from "../ui/spinner";
import { stackedThreadToast, toastManager } from "../ui/toast";
import {
  annotatePrompt,
  type AnnotateTarget,
  cancelVoiceModelDownload,
  closeModelDialog,
  discardAnnotateFile,
  downloadVoiceModel,
  moveAnnotateResult,
  readAnnotateFile,
  readVoiceModelStatus,
  returnAnnotatePrompt,
  startAnnotate,
  takeAnnotateResult,
  toggleAnnotate,
  useNativeAnnotateStore,
} from "./nativeAnnotate";

const errorText = (error: unknown) => (error instanceof Error ? error.message : String(error));

/** Opens T4's floating bar beside the paperclip, and puts its notes in this draft when it closes. */
export function ComposerAnnotateButton(props: {
  readonly target: AnnotateTarget;
  /** False while dictation or a question holds the editor; finished notes wait for it. */
  readonly acceptsNotes: boolean;
  /** Attaches the files and tells which reference each one the draft took goes by. */
  readonly attachFiles: (files: File[]) => Promise<ReadonlyMap<File, ComposerContextReference>>;
  readonly insertText: (text: string, draftKey: string) => boolean;
}) {
  const gt = useGT();
  const { target } = props;
  const phase = useNativeAnnotateStore((state) => state.phase);
  const modelNeeded = useNativeAnnotateStore((state) => state.modelNeededFor !== null);
  // This chat's own notes first, so ones waiting for another chat never hold them back.
  const ready = useNativeAnnotateStore(
    ({ results }) => results.find((result) => result.threadId === target.draftKey) ?? results[0],
  );
  const reportError = (error: unknown) =>
    toastManager.add(
      stackedThreadToast({
        type: "error",
        title: gt`Voice notes and drawing`,
        description: errorText(error),
      }),
    );

  const deliver = useStableCallback(async (sessionId: string) => {
    const result = takeAnnotateResult(sessionId);
    if (!result) return;
    const references = new Map<string, ComposerContextReference>();
    if (result.files.length > 0) {
      const files = await Promise.all(result.files.map(readAnnotateFile)).catch(
        (error: unknown) => {
          reportError(error);
          return [];
        },
      );
      const attached = files.length > 0 ? await props.attachFiles(files) : null;
      files.forEach((file, index) => {
        const reference = attached?.get(file);
        const source = result.files[index];
        if (!reference || !source) return;
        references.set(source.name, reference);
        // The draft holds its own copy now.
        void discardAnnotateFile(source);
      });
    }
    const prompt = annotatePrompt(result.segments, references);
    // Another chat may have opened while the files loaded; the notes then wait for their own.
    if (prompt && !props.insertText(`${prompt} `, result.threadId)) {
      returnAnnotatePrompt(result, prompt);
    }
    if (result.warning) toastManager.add({ type: "warning", title: result.warning });
  });

  const offerElsewhere = useStableCallback((sessionId: string) => {
    toastManager.add({
      type: "info",
      title: gt`Your notes are waiting in the chat where you started them`,
      actionProps: {
        children: gt`Add them here`,
        onClick: () => moveAnnotateResult(sessionId, target.draftKey),
      },
    });
  });

  const readyId = ready?.sessionId;
  const readyHere = ready?.threadId === target.draftKey;
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- moves notes finished in a native window into the draft that asked for them
  useEffect(() => {
    if (readyId === undefined) return;
    if (!readyHere) offerElsewhere(readyId);
    else if (props.acceptsNotes) void deliver(readyId);
  }, [readyId, readyHere, props.acceptsNotes, deliver, offerElsewhere]);

  const active = phase !== "idle";
  const label =
    phase === "recording"
      ? gt`Finish voice notes`
      : phase === "finishing"
        ? gt`Transcribing voice notes…`
        : phase === "starting"
          ? gt`Cancel voice notes`
          : gt`Voice notes and drawing`;
  return (
    <>
      <SharedTooltipTrigger
        render={
          <Button
            type="button"
            variant={active ? "secondary" : "ghost"}
            size="icon-sm"
            aria-label={label}
            title={label}
            aria-pressed={active}
            disabled={phase === "finishing"}
            onPointerDown={(event) => event.preventDefault()}
            onClick={() => void toggleAnnotate(target).catch(reportError)}
            className="shrink-0"
          />
        }
        label={label}
      >
        {phase === "starting" || phase === "finishing" ? (
          <Spinner aria-hidden size="sm" />
        ) : (
          <PencilIcon />
        )}
      </SharedTooltipTrigger>
      {modelNeeded ? <VoiceModelDialog target={target} onError={reportError} /> : null}
    </>
  );
}

/** Asks before the one download of the speech model. Drawing works without it. */
function VoiceModelDialog(props: {
  readonly target: AnnotateTarget;
  readonly onError: (error: unknown) => void;
}) {
  const { target } = props;
  const [downloading, setDownloading] = useState(false);
  const [percent, setPercent] = useState(0);
  const [error, setError] = useState<string | null>(null);

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- polls the native download, which has no progress event
  useEffect(() => {
    if (!downloading) return;
    const timer = window.setInterval(() => {
      void readVoiceModelStatus(target.environmentId)
        .then(({ downloaded, size }) => {
          if (size > 0) setPercent(Math.min(100, Math.floor((downloaded / size) * 100)));
        })
        .catch(() => undefined);
    }, 1000);
    return () => window.clearInterval(timer);
  }, [downloading, target.environmentId]);

  const start = (withoutMicrophone: boolean) =>
    void startAnnotate(target, withoutMicrophone).catch(props.onError);
  const download = async () => {
    setError(null);
    setDownloading(true);
    try {
      await downloadVoiceModel(target.environmentId);
      // Cancelling closed the dialog, so there is nothing to continue.
      if (useNativeAnnotateStore.getState().modelNeededFor !== null) start(false);
    } catch (cause) {
      setError(errorText(cause));
      setDownloading(false);
    }
  };
  const cancel = () => {
    if (downloading) void cancelVoiceModelDownload(target.environmentId).catch(() => undefined);
    closeModelDialog();
  };

  return (
    <AlertDialog open onOpenChange={(open) => (open ? undefined : cancel())}>
      <AlertDialogPopup>
        <AlertDialogHeader>
          <AlertDialogTitle>
            <T>Set up voice notes</T>
          </AlertDialogTitle>
          <AlertDialogDescription>
            <T>
              Download Parakeet Ultra (740 MB) once. Your voice is transcribed on this computer.
            </T>
          </AlertDialogDescription>
        </AlertDialogHeader>
        {downloading ? (
          <p
            role="status"
            className="flex items-center gap-2 px-6 pb-4 text-sm text-muted-foreground tabular-nums"
          >
            <Spinner aria-hidden size="sm" />
            <T>
              Downloading… <Var>{percent}</Var>%
            </T>
          </p>
        ) : null}
        {error ? (
          <p role="alert" className="px-6 pb-4 text-sm text-destructive">
            {error}
          </p>
        ) : null}
        <AlertDialogFooter>
          <Button variant="outline" onClick={cancel}>
            <T>Cancel</T>
          </Button>
          {downloading ? null : (
            <>
              <Button variant="outline" onClick={() => start(true)}>
                <T>Continue without microphone</T>
              </Button>
              <Button onClick={() => void download()}>
                <T>Download</T>
              </Button>
            </>
          )}
        </AlertDialogFooter>
      </AlertDialogPopup>
    </AlertDialog>
  );
}
