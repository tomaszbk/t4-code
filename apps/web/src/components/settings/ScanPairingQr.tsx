import { readPairingAppLink } from "@t3tools/shared/remote";
import { T, useGT } from "gt-react";
import { ScanQrCodeIcon } from "lucide-react";
import { type ComponentProps, useEffect, useRef, useState } from "react";

import { useStableCallback } from "~/hooks/useStableCallback";
import { readQrCodes } from "~/lib/qrReader";
import { isPhone } from "~/wailsBridge";

import { Button } from "../ui/button";
import {
  Dialog,
  DialogDescription,
  DialogHeader,
  DialogPanel,
  DialogPopup,
  DialogTitle,
} from "../ui/dialog";
import { parsePairingUrlFields } from "./ConnectionsSettings.logic";

export interface PairingFields {
  readonly host: string;
  readonly pairingCode: string;
}

/** The server and code of a scanned QR, or null when it is something else. */
export const readPairingQr = (text: string): PairingFields | null =>
  parsePairingUrlFields(readPairingAppLink(text) ?? text);

/** A phone always has the button, so a refused camera can say how to allow it. */
function useHasCamera(): boolean {
  const [hasCamera, setHasCamera] = useState(isPhone);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- asks the browser for its cameras once
  useEffect(() => {
    if (isPhone) return;
    let disposed = false;
    void navigator.mediaDevices
      ?.enumerateDevices()
      .then((devices) => {
        if (!disposed) setHasCamera(devices.some((device) => device.kind === "videoinput"));
      })
      .catch(() => undefined);
    return () => {
      disposed = true;
    };
  }, []);
  return hasCamera;
}

export function ScanPairingQr({
  onScan,
  ...button
}: Omit<ComponentProps<typeof Button>, "onClick" | "children"> & {
  readonly onScan: (fields: PairingFields) => void;
}) {
  const [open, setOpen] = useState(false);
  if (!useHasCamera()) return null;
  return (
    <>
      <Button {...button} onClick={() => setOpen(true)}>
        <ScanQrCodeIcon className="size-4" />
        <T>Scan QR</T>
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogPopup className="sm:max-w-sm">
          <DialogHeader>
            <DialogTitle>
              <T>Scan QR</T>
            </DialogTitle>
            <DialogDescription>
              {isPhone ? (
                <T>
                  Open Settings → Connections on your computer and scan the QR code. Other linked
                  computers connect automatically.
                </T>
              ) : (
                <T>
                  Run <code className="font-mono">t3 pair</code> on your computer.
                </T>
              )}
            </DialogDescription>
          </DialogHeader>
          <DialogPanel>
            {open ? (
              <Viewfinder
                onScan={(fields) => {
                  setOpen(false);
                  onScan(fields);
                }}
              />
            ) : null}
          </DialogPanel>
        </DialogPopup>
      </Dialog>
    </>
  );
}

function Viewfinder({ onScan }: { readonly onScan: (fields: PairingFields) => void }) {
  const gt = useGT();
  const videoRef = useRef<HTMLVideoElement>(null);
  const [error, setError] = useState<string | null>(null);
  const [foreign, setForeign] = useState(false);
  const [attempt, setAttempt] = useState(0);

  const describe = useStableCallback((cause: unknown) => {
    const name = cause instanceof DOMException ? cause.name : "";
    if (name === "NotAllowedError")
      return isPhone
        ? gt`Allow the camera for T4 in Android's settings, or paste the link instead.`
        : gt`Allow T4 to use the camera, or paste the link instead.`;
    if (name === "NotFoundError") return gt`This device has no camera. Paste the link instead.`;
    return gt`Could not open the camera. Close other apps that use it and try again.`;
  });
  const handleText = useStableCallback((text: string, stop: () => void) => {
    const fields = readPairingQr(text);
    if (!fields) {
      setForeign(true);
      return;
    }
    stop();
    onScan(fields);
  });

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- the camera is on exactly while the viewfinder is mounted
  useEffect(() => {
    const controller = new AbortController();
    let stream: MediaStream | undefined;
    const stop = () => {
      controller.abort();
      stream?.getTracks().forEach((track) => track.stop());
      stream = undefined;
    };
    void (async () => {
      if (!navigator.mediaDevices?.getUserMedia) {
        setError(describe(new DOMException("", "NotFoundError")));
        return;
      }
      try {
        stream = await navigator.mediaDevices.getUserMedia({
          audio: false,
          video: { facingMode: "environment", width: { ideal: 1280 }, height: { ideal: 1280 } },
        });
        const video = videoRef.current;
        // Closed while Android was asking.
        if (controller.signal.aborted || !video) return stop();
        video.srcObject = stream;
        await video.play();
        await readQrCodes(video, controller.signal, (text) => handleText(text, stop));
      } catch (cause) {
        const closed = controller.signal.aborted;
        stop();
        if (!closed) setError(describe(cause));
      }
    })();
    return stop;
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- Retry must request a fresh camera stream.
  }, [attempt, describe, handleText]);

  if (error !== null) {
    return (
      <div className="space-y-4">
        <p className="text-sm text-muted-foreground" role="alert">
          {error}
        </p>
        <Button
          variant="outline"
          className="w-full"
          onClick={() => {
            setError(null);
            setAttempt((current) => current + 1);
          }}
        >
          <T>Try again</T>
        </Button>
      </div>
    );
  }
  return (
    <div className="space-y-3">
      <div className="relative mx-auto aspect-square w-full max-w-sm overflow-hidden rounded-xl bg-black">
        <video ref={videoRef} muted playsInline className="size-full object-cover" />
        <div
          aria-hidden
          className="pointer-events-none absolute inset-[14%] rounded-2xl border-2 border-white/80"
        />
      </div>
      {foreign ? (
        <p className="text-center text-xs text-muted-foreground" role="status">
          <T>This is not a T3 pairing code.</T>
        </p>
      ) : null}
    </div>
  );
}
