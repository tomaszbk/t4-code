// Lo que Blood no dice de la ventana (anomalyco/blood#208): si está en pantalla completa, el doble clic en el
// encabezado, y las imágenes del portapapeles.
//
// El semáforo a 26 puntos de alto sale de una barra de herramientas vacía. En pantalla completa Blood la saca, así que
// no sirve para reconocer la ventana.
#import <AppKit/AppKit.h>
#import <objc/runtime.h>
#import "pantallas.h"

int32_t t4_mac_pantalla_completa(void) {
    for (NSWindow *w in NSApp.windows) {
        if ((w.styleMask & NSWindowStyleMaskFullScreen) != 0) { return 1; }
    }
    return 0;
}

// Los tres botones van adentro de la ventana, encima de lo que dibuja la app.
int32_t t4_mac_semaforo(void) { return 1; }

// --- El doble clic en el encabezado ---
//
// Lo que dibuja la app llega hasta arriba de todo, así que el clic no le toca nunca a la barra de título. macOS lo
// resuelve en ella: acá se hace lo mismo, con lo que la persona eligió en Ajustes del Sistema.

// `ALTO_ENCABEZADO` de pantalla.blood.
static const CGFloat ENCABEZADO = 52.0;

// Abajo del mouse no hay nada que tocar.
static BOOL libre = NO;

typedef enum { NADA, AGRANDAR, ACHICAR } AlDobleClic;

static AlDobleClic al_doble_clic(NSString *elegido) {
    if ([elegido isEqualToString:@"Minimize"]) { return ACHICAR; }
    if ([elegido isEqualToString:@"None"]) { return NADA; }
    return AGRANDAR; // «Maximize», «Fill» o sin elegir.
}

static BOOL en_el_encabezado(NSWindow *w, NSPoint p) {
    if (w == nil || w.toolbar == nil || (w.styleMask & NSWindowStyleMaskFullScreen) != 0) { return NO; }
    NSSize medida = w.contentView.bounds.size;
    return p.x >= 0 && p.x <= medida.width && p.y <= medida.height && p.y >= medida.height - ENCABEZADO;
}

static uint64_t clic_derecho;

static uint64_t empaquetar_derecho(double x, double y) {
    if (x < 0.0) x = 0.0;
    if (y < 0.0) y = 0.0;
    uint64_t x16 = (uint64_t)(x * 16.0 + 0.5);
    uint64_t y16 = (uint64_t)(y * 16.0 + 0.5);
    if (x16 > 0x3fffffffULL) x16 = 0x3fffffffULL;
    if (y16 > 0xffffffffULL) y16 = 0xffffffffULL;
    return (1ULL << 63) | (x16 << 32) | y16;
}

// Blood 0.0.28 no entrega el botón derecho a la escena (shell_mac.m lo deja pasar a AppKit, donde UiMetalView lo
// ignora). Acá se anota su posición sobre las vistas de Blood; en una vista web alojada queda en manos de WebKit.
static NSEvent *mirar_derecho(NSEvent *e) {
    NSWindow *w = e.window;
    if (!w || [w isKindOfClass:NSPanel.class] || !w.contentView) return e;
    NSView *cv = w.contentView;
    NSPoint p = [cv convertPoint:e.locationInWindow fromView:nil];
    if (!NSPointInRect(p, cv.bounds)) return e;
    NSPoint sp = cv.superview ? [cv.superview convertPoint:e.locationInWindow fromView:nil] : e.locationInWindow;
    NSView *hit = [cv hitTest:sp];
    NSString *cls = hit ? NSStringFromClass(hit.class) : @"";
    BOOL esBlood = (hit == cv) || [cls isEqualToString:@"UiMetalView"] || [cls isEqualToString:@"UiOverlayMetalView"]
        || [hit isKindOfClass:NSVisualEffectView.class] || [cls isEqualToString:@"NSGlassEffectView"];
    if (!esBlood) return e;
    double x = p.x;
    double y = cv.isFlipped ? p.y : (cv.bounds.size.height - p.y);
    if (hit && ([cls isEqualToString:@"UiMetalView"] || [cls isEqualToString:@"UiOverlayMetalView"])) {
        NSPoint mp = [hit convertPoint:e.locationInWindow fromView:nil];
        x = mp.x;
        y = hit.isFlipped ? mp.y : (hit.bounds.size.height - mp.y);
    }
    clic_derecho = empaquetar_derecho(x, y);
    return nil;
}

uint64_t t4_mac_derecho(void) {
    uint64_t d = clic_derecho;
    clic_derecho = 0;
    return d;
}

// Se queda con el segundo clic, apretar y soltar, y actúa al soltarlo, como la barra de título.
static NSEvent *mirar_clic(NSEvent *e) {
    if (e.type == NSEventTypeRightMouseDown) return mirar_derecho(e);
    static BOOL apretado = NO;
    if (e.type == NSEventTypeLeftMouseDown) {
        apretado = e.clickCount == 2 && libre && en_el_encabezado(e.window, e.locationInWindow);
        return apretado ? nil : e;
    }
    if (!apretado) { return e; }
    apretado = NO;
    switch (al_doble_clic([NSUserDefaults.standardUserDefaults stringForKey:@"AppleActionOnDoubleClick"])) {
        case AGRANDAR: [e.window performZoom:nil]; break;
        case ACHICAR: [e.window performMiniaturize:nil]; break;
        case NADA: break;
    }
    return nil;
}

static NSSet *pantallas(void) {
    NSMutableSet *ids = [NSMutableSet set];
    for (NSScreen *s in NSScreen.screens) {
        NSNumber *n = s.deviceDescription[@"NSScreenNumber"];
        if (n) [ids addObject:n];
    }
    return ids;
}

static BOOL revisarPosicion;

static void revisar_ventana(void) {
    for (NSWindow *w in NSApp.windows) {
        if (w.toolbar == nil || [w isKindOfClass:NSPanel.class] || !w.visible || w.miniaturized ||
            w.inLiveResize || (w.styleMask & NSWindowStyleMaskFullScreen) || w.zoomed) continue;
        NSScreen *s = w.screen ?: NSScreen.mainScreen;
        if (!s) return;
        revisarPosicion = NO;
        NSRect r = t4_en_pantalla(w.frame, s.visibleFrame, w.minSize);
        if (!NSEqualRects(r, w.frame)) [w setFrame:r display:YES];
        return;
    }
}

// --- Soltar archivos sobre la ventana ---
//
// Blood no recibe arrastres (anomalyco/blood#166). AppKit le pasa a la ventana lo que ninguna vista toma, y la ventana
// a su delegado, que es de Blood: alcanza con agregarle los métodos que no tiene. Ver docs/parches-blood.md.

static NSData *soltado;
// Hay archivos que se pueden soltar arriba de la ventana.
static int32_t arrastran;

static NSArray<NSURL *> *archivos_de(id<NSDraggingInfo> d) {
    return [d.draggingPasteboard readObjectsForClasses:@[NSURL.class] options:@{NSPasteboardURLReadingFileURLsOnlyKey: @YES}];
}

static NSDragOperation al_entrar(id yo, SEL cual, id<NSDraggingInfo> d) {
    (void)yo; (void)cual;
    arrastran = (d.draggingSourceOperationMask & NSDragOperationCopy) && archivos_de(d).count;
    return arrastran ? NSDragOperationCopy : NSDragOperationNone;
}

// Se fueron de la ventana, o se terminó en cualquier otro lado.
static void al_salir(id yo, SEL cual, id<NSDraggingInfo> d) { (void)yo; (void)cual; (void)d; arrastran = 0; }

static BOOL al_preparar(id yo, SEL cual, id<NSDraggingInfo> d) { (void)yo; (void)cual; (void)d; return YES; }

static BOOL al_soltar(id yo, SEL cual, id<NSDraggingInfo> d) {
    (void)yo; (void)cual;
    arrastran = 0;
    NSMutableString *lista = [NSMutableString new];
    // Finder puede dar una referencia al archivo en vez de su ruta.
    for (NSURL *u in archivos_de(d)) [lista appendFormat:@"%@\n", (u.filePathURL ?: u).absoluteString];
    if (!lista.length) return NO;
    soltado = [lista dataUsingEncoding:NSUTF8StringEncoding];
    return YES;
}

static void recibir_archivos(NSWindow *w) {
    Class c = object_getClass(w.delegate);
    // Si un Blood nuevo ya los recibe, quedan los suyos.
    if (!c || [w.delegate respondsToSelector:@selector(performDragOperation:)]) return;
    char entrar[32];
    snprintf(entrar, sizeof entrar, "%s@:@", @encode(NSDragOperation));
    class_addMethod(c, @selector(draggingEntered:), (IMP)al_entrar, entrar);
    class_addMethod(c, @selector(draggingExited:), (IMP)al_salir, "v@:@");
    class_addMethod(c, @selector(draggingEnded:), (IMP)al_salir, "v@:@");
    class_addMethod(c, @selector(prepareForDragOperation:), (IMP)al_preparar, "B@:@");
    class_addMethod(c, @selector(performDragOperation:), (IMP)al_soltar, "B@:@");
    [w registerForDraggedTypes:@[NSPasteboardTypeFileURL]];
}

int32_t t4_mac_arrastran(void) { return arrastran; }

// Si no entra todo, van los primeros renglones enteros.
uint64_t t4_mac_soltado(uint8_t *sale, uint64_t entra) {
    NSData *datos = soltado;
    soltado = nil;
    uint64_t n = MIN(datos.length, entra);
    const char *p = datos.bytes;
    if (n < datos.length) while (n && p[n - 1] != '\n') n--;
    if (n) memcpy(sale, p, n);
    return n;
}

int32_t t4_mac_turno(int32_t ancho, int32_t alto, int32_t esta_libre) {
    (void)ancho; (void)alto;
    static id oyente = nil;
    if (oyente == nil) {
        oyente = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskLeftMouseDown | NSEventMaskLeftMouseUp | NSEventMaskRightMouseDown handler:^NSEvent *(NSEvent *e) { return mirar_clic(e); }];
        for (NSWindow *w in NSApp.windows) if (w.toolbar && ![w isKindOfClass:NSPanel.class]) recibir_archivos(w);
        __block NSSet *anteriores = pantallas();
        [NSNotificationCenter.defaultCenter addObserverForName:NSApplicationDidChangeScreenParametersNotification
            object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *n) {
                (void)n;
                NSSet *actuales = pantallas();
                if (!actuales.count) return;
                if (![anteriores isSubsetOfSet:actuales]) revisarPosicion = YES;
                anteriores = actuales;
            }];
    }
    if (revisarPosicion) revisar_ventana();
    libre = esta_libre != 0;
    return 0;
}

// --- Elegir una carpeta ---

// Todo en el hilo de AppKit. El panel no retiene memoria de Blood ni detiene su
// bucle. Como en GTK, [] significa cancelar y [ruta] es la única selección.
int32_t t4_mac_carpeta(int32_t accion, const uint8_t *en, uint64_t largo, uint8_t *sale, uint64_t entra) {
    static NSOpenPanel *panel;
    static NSData *resultado;
    static uint64_t pedido;
    @autoreleasepool {
        if (accion < 0) {
            NSOpenPanel *anterior = panel;
            panel = nil;
            resultado = nil;
            [anterior cancel:nil];
            return 0;
        }
        if (accion == 1) {
            if (panel || !NSApp) return -1;
            panel = NSOpenPanel.openPanel;
            if (!panel) return -1;
            panel.title = @"Choose folder";
            panel.prompt = @"Choose";
            panel.canChooseFiles = NO;
            panel.canChooseDirectories = YES;
            panel.allowsMultipleSelection = NO;
            if (largo) {
                NSString *inicio = [[NSString alloc] initWithBytes:en length:largo encoding:NSUTF8StringEncoding];
                if (inicio.isAbsolutePath) panel.directoryURL = [NSURL fileURLWithPath:inicio isDirectory:YES];
            }
            uint64_t origen = ++pedido;
            [panel beginWithCompletionHandler:^(NSModalResponse respuesta) {
                // Una cancelación por cambio de hilo puede terminar después de abrir otro panel.
                if (!panel || origen != pedido) return;
                NSArray *rutas = nil;
                if (respuesta == NSModalResponseCancel) rutas = @[];
                if (respuesta == NSModalResponseOK && panel.URL.isFileURL && panel.URL.path.isAbsolutePath)
                    rutas = @[panel.URL.path];
                resultado = rutas ? [NSJSONSerialization dataWithJSONObject:rutas options:0 error:nil] : nil;
                if (!resultado) resultado = NSData.data;
            }];
            return 0;
        }
        if (!panel) return -1;
        if (!resultado) return 0;
        NSData *datos = resultado;
        panel = nil;
        resultado = nil;
        if (!datos.length || datos.length > entra) return -1;
        [datos getBytes:sale length:datos.length];
        return (int32_t)datos.length;
    }
}

// --- Copiar y pegar fotos y archivos ---

int64_t t4_mac_portapapeles_cambio(void) {
    return (int64_t)[[NSPasteboard generalPasteboard] changeCount];
}

int32_t t4_mac_copiar_archivo(const uint8_t *ruta, uint64_t largo, int32_t descargado) {
    @autoreleasepool {
        NSString *nombre = [[NSString alloc] initWithBytes:ruta length:largo encoding:NSUTF8StringEncoding];
        if (!nombre.isAbsolutePath || ![NSFileManager.defaultManager isReadableFileAtPath:nombre]) return 0;
        NSURL *archivo = [NSURL fileURLWithPath:nombre isDirectory:NO];
        NSNumber *regular = nil;
        if (![archivo getResourceValue:&regular forKey:NSURLIsRegularFileKey error:nil] || !regular.boolValue) return 0;
        // Sólo a la copia descargada. El original del proyecto no se modifica.
        if (descargado) {
            NSDictionary *marca = @{@"LSQuarantineAgentName": @"T4", @"LSQuarantineType": @"LSQuarantineTypeOtherDownload"};
            [archivo setResourceValue:marca forKey:NSURLQuarantinePropertiesKey error:nil];
        }
        NSPasteboard *p = NSPasteboard.generalPasteboard;
        [p clearContents];
        return [p writeObjects:@[archivo]] ? 1 : 0;
    }
}

static NSData *imagen_png(NSPasteboard *p) {
    NSData *png = [p dataForType:NSPasteboardTypePNG];
    if (png.length > 0) { return png; }
    NSData *tiff = [p dataForType:NSPasteboardTypeTIFF];
    if (tiff.length == 0) {
        // Otro formato que macOS sepa leer, como HEIC o PDF.
        if (![p canReadObjectForClasses:@[NSImage.class] options:nil]) { return nil; }
        NSImage *imagen = [p readObjectsForClasses:@[NSImage.class] options:nil].firstObject;
        tiff = imagen.TIFFRepresentation;
    }
    if (tiff.length == 0) { return nil; }
    return [[NSBitmapImageRep imageRepWithData:tiff] representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
}

// Una ruta puede contener saltos de línea. Conservar la lista del Finder como
// tal para no confundir partes de un nombre con archivos para subir.
static NSArray<NSString *> *por_adjuntar(NSPasteboard *p, NSString *en) {
    NSArray<NSURL *> *archivos = [p readObjectsForClasses:@[NSURL.class] options:@{NSPasteboardURLReadingFileURLsOnlyKey: @YES}];
    if (archivos.count > 0) { return [archivos valueForKey:@"path"]; }
    NSData *png = imagen_png(p);
    if (png.length == 0) { return @[]; }
    [NSFileManager.defaultManager createDirectoryAtPath:en.stringByDeletingLastPathComponent withIntermediateDirectories:YES attributes:@{NSFilePosixPermissions: @0700} error:nil];
    return [png writeToFile:en atomically:YES] ? @[en] : @[];
}

uint64_t t4_mac_por_adjuntar(const uint8_t *en, uint64_t largo, uint8_t *sale, uint64_t entra) {
    @autoreleasepool {
        NSString *ruta = [[NSString alloc] initWithBytes:en length:largo encoding:NSUTF8StringEncoding];
        if (ruta.length == 0) { return 0; }
        NSData *rutas = [NSJSONSerialization dataWithJSONObject:por_adjuntar(NSPasteboard.generalPasteboard, ruta) options:0 error:nil];
        if (rutas.length > entra) { return 0; }
        [rutas getBytes:sale length:rutas.length];
        return rutas.length;
    }
}

// Lo que sigue es de linux/ventana.c: en la Mac los botones, mover y estirar son del sistema.
int32_t t4_mac_botones(void) { return 0; }
int32_t t4_mac_pedir(int32_t que) { (void)que; return 0; }
