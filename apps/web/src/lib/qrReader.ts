/** Reads QR codes from a playing video: the system's detector first, then jsQR. */

interface SystemDetector {
  detect: (source: CanvasImageSource) => Promise<ReadonlyArray<{ readonly rawValue: string }>>;
}
interface SystemDetectorConstructor {
  new (options: { formats: ReadonlyArray<string> }): SystemDetector;
  getSupportedFormats: () => Promise<ReadonlyArray<string>>;
}

// Enough for the code `t3 pair` prints, and quick on a phone.
const FRAME_SIZE = 640;

async function systemDetector(): Promise<SystemDetector | null> {
  const Detector = (globalThis as { BarcodeDetector?: SystemDetectorConstructor }).BarcodeDetector;
  if (!Detector) return null;
  try {
    const formats = await Detector.getSupportedFormats();
    return formats.includes("qr_code") ? new Detector({ formats: ["qr_code"] }) : null;
  } catch {
    return null;
  }
}

/** The square of the video that the viewfinder shows. */
export function centerSquare(width: number, height: number) {
  const size = Math.min(width, height);
  return { x: (width - size) / 2, y: (height - size) / 2, size };
}

/** Calls `onText` for each code it sees until `signal` aborts. */
export async function readQrCodes(
  video: HTMLVideoElement,
  signal: AbortSignal,
  onText: (text: string) => void,
): Promise<void> {
  const [{ default: jsQR }, detector] = await Promise.all([import("jsqr"), systemDetector()]);
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = FRAME_SIZE;
  const context = canvas.getContext("2d", { willReadFrequently: true });
  if (!context) return;
  let system = detector;
  while (!signal.aborted) {
    if (video.readyState >= video.HAVE_CURRENT_DATA && video.videoWidth > 0) {
      const { x, y, size } = centerSquare(video.videoWidth, video.videoHeight);
      context.drawImage(video, x, y, size, size, 0, 0, FRAME_SIZE, FRAME_SIZE);
      let text: string | undefined;
      if (system) {
        try {
          text = (await system.detect(canvas))[0]?.rawValue;
        } catch {
          // A WebView may offer the detector and lack the service behind it.
          system = null;
        }
      }
      // Dark terminals print the code in reverse, which system detectors miss.
      text ||= jsQR(
        context.getImageData(0, 0, FRAME_SIZE, FRAME_SIZE).data,
        FRAME_SIZE,
        FRAME_SIZE,
        {
          inversionAttempts: "attemptBoth",
        },
      )?.data;
      if (text && !signal.aborted) onText(text);
    }
    await new Promise((resolve) => setTimeout(resolve, 120));
  }
}
