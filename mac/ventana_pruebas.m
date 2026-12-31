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
        NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 90, 60) styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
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

        // Botón derecho sobre la ventana de Blood: pasa a origen arriba-izquierda y se entrega una sola vez.
        assert(!t4_mac_derecho());
        NSEvent *der = [NSEvent mouseEventWithType:NSEventTypeRightMouseDown location:NSMakePoint(24.5, 15.0)
            modifierFlags:0 timestamp:1.0 windowNumber:w.windowNumber context:nil eventNumber:1 clickCount:1 pressure:1.0];
        assert(mirar_clic(der) == nil);
        uint64_t pack = t4_mac_derecho();
        assert((pack & (1ULL << 63)) != 0 && (pack & (1ULL << 62)) == 0);
        double esperado_y = w.contentView.bounds.size.height - 15.0;
        assert(((pack >> 32) & 0x3fffffffULL) == (uint64_t)(24.5 * 16.0) && (pack & 0xffffffffULL) == (uint64_t)(esperado_y * 16.0));
        assert(!t4_mac_derecho());

        // Sobre un control nativo (como una vista web alojada) no se intercepta.
        NSTextField *nativo = [[NSTextField alloc] initWithFrame:NSMakeRect(0, 0, 40, 30)];
        [w.contentView addSubview:nativo];
        NSEvent *enNativo = [NSEvent mouseEventWithType:NSEventTypeRightMouseDown location:NSMakePoint(10.0, 10.0)
            modifierFlags:0 timestamp:2.0 windowNumber:w.windowNumber context:nil eventNumber:2 clickCount:1 pressure:1.0];
        assert(mirar_clic(enNativo) == enNativo && !t4_mac_derecho());

        // En un panel flotante (como el selector de carpetas) tampoco se intercepta.
        NSPanel *pnl = [[NSPanel alloc] initWithContentRect:NSMakeRect(0, 0, 80, 60) styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:YES];
        pnl.releasedWhenClosed = NO;
        NSEvent *enPanel = [NSEvent mouseEventWithType:NSEventTypeRightMouseDown location:NSMakePoint(10.0, 10.0)
            modifierFlags:0 timestamp:3.0 windowNumber:pnl.windowNumber context:nil eventNumber:3 clickCount:1 pressure:1.0];
        assert(mirar_clic(enPanel) == enPanel && !t4_mac_derecho());
        puts("OK");
    }
    return 0;
}
