import { describe, expect, it, vi } from "vite-plus/test";
import { observeSelectionActions, resolveSelectionToolbarPosition } from "./selectionActions";

describe("observeSelectionActions", () => {
  it("consumes Escape only while an action element is shown", () => {
    using stack = new DisposableStack();
    // A side chat pane listens around the viewport; the main chat listens on the window.
    const pane = stack.adopt(document.body.appendChild(document.createElement("div")), (e) =>
      e.remove(),
    );
    const element = pane.appendChild(document.createElement("div"));
    let actionElement: HTMLElement | null = document.createElement("button");
    const onDismiss = vi.fn(() => {
      actionElement = null;
    });
    const actions = observeSelectionActions({
      element,
      getActionElement: () => actionElement,
      onSelection: () => {},
      onDismiss,
    });
    stack.defer(() => actions.dispose());
    const reached: string[] = [];
    const onPane = () => reached.push("pane");
    const onWindow = () => reached.push("window");
    pane.addEventListener("keydown", onPane);
    window.addEventListener("keydown", onWindow);
    stack.defer(() => {
      pane.removeEventListener("keydown", onPane);
      window.removeEventListener("keydown", onWindow);
    });
    const escape = (target: EventTarget) => {
      const event = new KeyboardEvent("keydown", {
        key: "Escape",
        bubbles: true,
        cancelable: true,
      });
      target.dispatchEvent(event);
      return event.defaultPrevented;
    };

    expect(escape(element)).toBe(true);
    expect(reached).toEqual([]);
    expect(escape(element)).toBe(false);
    expect(reached).toEqual(["pane", "window"]);

    reached.length = 0;
    actionElement = document.createElement("button");
    expect(escape(document.body)).toBe(true);
    expect(reached).toEqual([]);
    expect(onDismiss).toHaveBeenCalledTimes(3);
  });

  it("shows the actions again when the window regains focus with the same selection", async () => {
    using stack = new DisposableStack();
    const element = stack.adopt(document.body.appendChild(document.createElement("p")), (e) =>
      e.remove(),
    );
    element.textContent = "Selected reply text";
    let shown = false;
    const actions = observeSelectionActions({
      element,
      restoreAfterScroll: true,
      onSelection: () => {
        shown = window.getSelection()?.toString() === "Selected reply text";
      },
      onDismiss: () => {
        shown = false;
      },
    });
    stack.defer(() => actions.dispose());
    stack.defer(() => window.getSelection()?.removeAllRanges());
    element.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, isPrimary: true }));
    window.getSelection()?.selectAllChildren(element);
    element.dispatchEvent(new PointerEvent("pointerup", { bubbles: true, isPrimary: true }));
    element.dispatchEvent(new MouseEvent("mouseup", { bubbles: true, detail: 1 }));
    await expect.poll(() => shown).toBe(true);

    window.dispatchEvent(new FocusEvent("blur"));
    window.dispatchEvent(new FocusEvent("focus"));

    expect(window.getSelection()?.toString()).toBe("Selected reply text");
    await expect.poll(() => shown).toBe(true);
  });

  it("shows actions for Android-style touch long-press selection and handle drags", async () => {
    using stack = new DisposableStack();
    const element = stack.adopt(document.body.appendChild(document.createElement("p")), (e) =>
      e.remove(),
    );
    element.textContent = "Selected reply text on phone";
    const onSelection = vi.fn();
    const actions = observeSelectionActions({
      element,
      onSelection,
      onDismiss: () => {},
    });
    stack.defer(() => actions.dispose());
    stack.defer(() => window.getSelection()?.removeAllRanges());
    document.addEventListener("selectionchange", actions.selectionChanged);
    stack.defer(() => document.removeEventListener("selectionchange", actions.selectionChanged));

    element.dispatchEvent(
      new PointerEvent("pointerdown", { bubbles: true, isPrimary: true, pointerType: "touch" }),
    );
    window.getSelection()?.selectAllChildren(element);
    element.dispatchEvent(new PointerEvent("contextmenu", { bubbles: true, pointerType: "touch" }));
    window.dispatchEvent(
      new PointerEvent("pointercancel", { bubbles: true, isPrimary: true, pointerType: "touch" }),
    );
    await expect.poll(() => onSelection.mock.calls.length).toBe(1);
    expect(onSelection).toHaveBeenLastCalledWith(null);

    // Dragging native selection handles fires selectionchange without pointerdown/mouseup.
    actions.selectionChanged();
    await expect.poll(() => onSelection.mock.calls.length).toBe(2);
  });

  it("dismisses on desktop mouse contextmenu", () => {
    using stack = new DisposableStack();
    const element = stack.adopt(document.body.appendChild(document.createElement("p")), (e) =>
      e.remove(),
    );
    element.textContent = "Selected reply text";
    const onSelection = vi.fn();
    const onDismiss = vi.fn();
    const actions = observeSelectionActions({
      element,
      onSelection,
      onDismiss,
    });
    stack.defer(() => actions.dispose());

    element.dispatchEvent(
      new PointerEvent("pointerdown", {
        bubbles: true,
        isPrimary: true,
        button: 2,
        pointerType: "mouse",
      }),
    );
    element.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true }));
    actions.selectionChanged();

    expect(onDismiss).toHaveBeenCalledWith("interaction");
    expect(actions.pending).toBe(false);
    expect(onSelection).not.toHaveBeenCalled();
  });
});

describe("resolveSelectionToolbarPosition", () => {
  it("places touch toolbars below selection to avoid overlapping native selection bars", () => {
    const position = resolveSelectionToolbarPosition({
      bounds: { left: 0, top: 48, right: 390, bottom: 720 },
      viewport: { width: 390, height: 844 },
      selection: { top: 240, bottom: 280 },
      anchorLeft: 16,
      preferBelow: true,
      size: { width: 120, height: 36 },
    });
    expect(position.y).toBe(308);
  });
});
