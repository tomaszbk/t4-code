import { create } from "zustand";

import {
  type ComposerContextReference,
  formatInlineContextReference,
  stripInlineContextReferences,
} from "@t3tools/client-runtime/composer-editor/inline-context-references";

import { callT4, nativeAnnotateAvailable, onT4Event } from "../../wailsBridge";

/**
 * T4's floating bar for drawing, screenshots, clips and voice notes. Go owns the session
 * (voice_service.go, internal/overlay); this follows its state and keeps finished notes until
 * the composer they were started from takes them.
 */
type AnnotatePhase = "idle" | "starting" | "recording" | "finishing";

export interface AnnotateFile {
  readonly path: string;
  readonly name: string;
  readonly mimeType: string;
}

/** Words, or the name of the file that goes between them. */
export type AnnotateSegment = { readonly text: string } | { readonly file: string };

export interface AnnotateResult {
  readonly sessionId: string;
  /** The draft that was open when the session started. */
  readonly threadId: string;
  readonly segments: ReadonlyArray<AnnotateSegment>;
  readonly files: ReadonlyArray<AnnotateFile>;
  readonly cancelled: boolean;
  readonly warning?: string;
}

export interface AnnotateTarget {
  readonly environmentId: string;
  readonly draftKey: string;
  readonly dark: boolean;
}

const RESULTS_KEY = "t4:annotate-results";

function readResults(): ReadonlyArray<AnnotateResult> {
  try {
    const stored: unknown = JSON.parse(window.localStorage.getItem(RESULTS_KEY) ?? "[]");
    // Notes saved by an older T4 had no segments.
    return Array.isArray(stored)
      ? (stored as AnnotateResult[]).filter((result) => Array.isArray(result.segments))
      : [];
  } catch {
    return [];
  }
}

export const useNativeAnnotateStore = create<{
  readonly phase: AnnotatePhase;
  readonly results: ReadonlyArray<AnnotateResult>;
  /** Set while the person decides about downloading the speech model. */
  readonly modelNeededFor: AnnotateTarget | null;
}>(() => ({
  phase: "idle",
  // Notes that finished during a reload are not lost with the page.
  results: nativeAnnotateAvailable ? readResults() : [],
  modelNeededFor: null,
}));

const { getState, setState } = useNativeAnnotateStore;

function setResults(results: ReadonlyArray<AnnotateResult>) {
  setState({ results });
  try {
    window.localStorage.setItem(RESULTS_KEY, JSON.stringify(results));
  } catch {}
}

if (nativeAnnotateAvailable) {
  onT4Event<{ readonly phase: string }>("t4:annotate-state", ({ phase }) =>
    setState({ phase: phase === "recording" || phase === "finishing" ? phase : "idle" }),
  );
  onT4Event<AnnotateResult>("t4:annotate-complete", (result) => {
    setState({ phase: "idle" });
    if (!result.cancelled) setResults([...getState().results, result]);
  });
}

/** Takes a finished session out of the queue, so only one composer adds it. */
export function takeAnnotateResult(sessionId: string): AnnotateResult | undefined {
  const { results } = getState();
  const taken = results.find((result) => result.sessionId === sessionId);
  if (taken) setResults(results.filter((result) => result !== taken));
  return taken;
}

/**
 * The notes as the composer stores them: each file becomes the reference that the editor shows
 * as one of its inline chips. A file that could not be attached leaves no trace in the text.
 */
export function annotatePrompt(
  segments: ReadonlyArray<AnnotateSegment>,
  references: ReadonlyMap<string, ComposerContextReference>,
): string {
  let prompt = "";
  for (const segment of segments) {
    if ("text" in segment) {
      prompt += prompt.endsWith(" ") ? segment.text.trimStart() : segment.text;
      continue;
    }
    const reference = references.get(segment.file);
    if (reference) prompt += formatInlineContextReference(reference);
  }
  return prompt.trim();
}

/** Puts back notes that could not be added. The draft already has their files. */
export const returnAnnotatePrompt = (result: AnnotateResult, prompt: string) =>
  setResults([...getState().results, { ...result, segments: [{ text: prompt }], files: [] }]);

/** Sends notes whose own draft is gone, or closed, to the one that is open. */
export function moveAnnotateResult(sessionId: string, draftKey: string) {
  setResults(
    getState().results.map((result) =>
      result.sessionId === sessionId
        ? {
            ...result,
            threadId: draftKey,
            // Files already attached to the first draft stay there.
            segments: result.segments.map((segment) =>
              "text" in segment ? { text: stripInlineContextReferences(segment.text) } : segment,
            ),
          }
        : result,
    ),
  );
}

export async function readAnnotateFile(file: AnnotateFile): Promise<File> {
  const response = await fetch(`/__t4_annotate_file?path=${encodeURIComponent(file.path)}`);
  if (!response.ok) throw new Error(await response.text());
  return new File([await response.blob()], file.name, { type: file.mimeType });
}

export const discardAnnotateFile = (file: AnnotateFile) =>
  callT4("DiscardLocalFile", file.path).catch(() => undefined);

export async function startAnnotate(target: AnnotateTarget, withoutMicrophone = false) {
  setState({ modelNeededFor: null, phase: "starting" });
  try {
    const started = await callT4<{ needsModelDownload: boolean; cancelled: boolean }>(
      "StartNativeAnnotateSession",
      target.environmentId,
      target.draftKey,
      target.dark,
      withoutMicrophone,
    );
    // From here on the phase follows t4:annotate-state.
    if (started.needsModelDownload) setState({ modelNeededFor: target });
    if (started.needsModelDownload || started.cancelled) setState({ phase: "idle" });
  } catch (error) {
    setState({ phase: "idle" });
    throw error;
  }
}

/** The pencil: starts a session, finishes the open one, or stops one that is still starting. */
export async function toggleAnnotate(target: AnnotateTarget) {
  switch (getState().phase) {
    case "idle":
      return startAnnotate(target);
    case "starting":
      return callT4<void>("CancelNativeAnnotateSession");
    case "recording":
      return callT4<void>("FinishNativeAnnotateSession");
    case "finishing":
      return;
  }
}

export const closeModelDialog = () => setState({ modelNeededFor: null });

export interface VoiceModelStatus {
  readonly installing: boolean;
  readonly downloaded: number;
  readonly size: number;
}

export const readVoiceModelStatus = (environmentId: string) =>
  callT4<VoiceModelStatus>("GetVoiceStatus", environmentId);
export const downloadVoiceModel = (environmentId: string) =>
  callT4<void>("DownloadParakeetModel", environmentId);
export const cancelVoiceModelDownload = (environmentId: string) =>
  callT4<void>("CancelParakeetDownload", environmentId);
