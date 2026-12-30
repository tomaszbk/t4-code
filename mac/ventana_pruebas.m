// clang -fobjc-arc -std=c23 -Wall -Wextra -Werror -framework AppKit mac/ventana_pruebas.m -o build/ventana-pruebas && build/ventana-pruebas
// Suelta archivos sobre una ventana que no se muestra. No usa el portapapeles ni mueve el mouse.
#import "ventana.m"
#include <assert.h>

@interface Arrastre : NSObject
@property(nonatomic) NSPasteboard *draggingPasteboard;
@property(nonatomic) NSDragOperation draggingSourceOperationMask;
@end
@implementation Arrastre
@end

// Como el de Blood, no sabe nada de arrastres.
@interface Delegado : NSObject <NSWindowDelegate>
@end
@implementation Delegado
@end

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
        NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 90, 60) styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:YES];
        w.releasedWhenClosed = NO;
        w.toolbar = [[NSToolbar alloc] initWithIdentifier:@"prueba"];
        Delegado *delegado = [Delegado new];
        w.delegate = delegado;
        Arrastre *a = [Arrastre new];
        a.draggingPasteboard = [NSPasteboard pasteboardWithUniqueName];
        a.draggingSourceOperationMask = NSDragOperationCopy;
        id<NSDraggingInfo> d = (id)a;
        id<NSDraggingDestination> destino = (id)w;
        uint8_t sale[256];

        assert(![destino performDragOperation:d] && ![(NSView *)(id)w registeredDraggedTypes].count);
        t4_mac_turno(90, 60, 0);
        assert([[(NSView *)(id)w registeredDraggedTypes] containsObject:NSPasteboardTypeFileURL]);

        // Un texto o un enlace de la web no es un archivo.
        [a.draggingPasteboard writeObjects:@[[NSURL URLWithString:@"https://example.com/x"]]];
        assert([destino draggingEntered:d] == NSDragOperationNone && !t4_mac_arrastran() && ![destino performDragOperation:d]);
        assert(!t4_mac_soltado(sale, sizeof sale));

        [a.draggingPasteboard clearContents];
        [a.draggingPasteboard writeObjects:@[[NSURL fileURLWithPath:@"/tmp/a b%.txt" isDirectory:NO], [NSURL fileURLWithPath:@"/tmp/ñ" isDirectory:NO]]];
        // El marco se ve mientras están arriba: se va al salir, al cancelar y al soltar.
        assert([destino draggingEntered:d] == NSDragOperationCopy && t4_mac_arrastran());
        [destino draggingExited:d];
        assert(!t4_mac_arrastran() && [destino draggingEntered:d] == NSDragOperationCopy && t4_mac_arrastran());
        [destino draggingEnded:d];
        assert(!t4_mac_arrastran() && [destino draggingEntered:d] == NSDragOperationCopy);
        assert([destino prepareForDragOperation:d] && [destino performDragOperation:d] && !t4_mac_arrastran());
        const char uno[] = "file:///tmp/a%20b%25.txt\n", dos[] = "file:///tmp/n%CC%83\n";
        uint64_t n = t4_mac_soltado(sale, sizeof sale);
        assert(n == sizeof uno + sizeof dos - 2 && !memcmp(sale, uno, sizeof uno - 1));
        // AppKit separa la tilde de la letra, igual que al pegar. Se entrega una sola vez, y por renglones enteros.
        assert(!t4_mac_soltado(sale, sizeof sale));
        assert([destino performDragOperation:d] && t4_mac_soltado(sale, sizeof uno + 3) == sizeof uno - 1);

        a.draggingSourceOperationMask = NSDragOperationMove;
        assert([destino draggingEntered:d] == NSDragOperationNone && !t4_mac_arrastran());
        [a.draggingPasteboard releaseGlobally];
        puts("OK");
    }
    return 0;
}
