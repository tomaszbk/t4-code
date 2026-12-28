// Freefall sobre Quartz y Accessibility. El aro nunca recibe eventos. Sólo se
// invoca AXPress sobre el mismo botón que se identificó antes de preguntar.
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <Carbon/Carbon.h>
#include "../src/freefall.h"

@interface T4AroFreefall : NSView
@end
@implementation T4AroFreefall
- (void)drawRect:(NSRect)rect {
    (void)rect;
    NSBezierPath *aro = [NSBezierPath bezierPathWithOvalInRect:NSInsetRect(self.bounds, 6, 6)];
    [NSColor.blackColor setStroke];
    aro.lineWidth = 8;
    [aro stroke];
    [[NSColor colorWithSRGBRed:0.28 green:1 blue:0.88 alpha:1] setStroke];
    aro.lineWidth = 5;
    [aro stroke];
}
@end

static NSPanel *guia;
static CFMachPortRef escucha;
static CFRunLoopSourceRef fuente;
static NSRunningApplication *programa;
static id ventanaAX, botonAX;
static CGRect marco, marcoBoton;
static bool requiereControl;
static uint32_t teclas, rueda, secundarios, primarios;

static uint64_t ff_ahora(void) { return clock_gettime_nsec_np(CLOCK_MONOTONIC) / 1000000; }

static uint32_t cuenta(CGEventType tipo) {
    return CGEventSourceCounterForEventType(kCGEventSourceStateHIDSystemState, tipo);
}

static void contar(void) {
    teclas = cuenta(kCGEventKeyDown);
    rueda = cuenta(kCGEventScrollWheel);
    secundarios = cuenta(kCGEventRightMouseDown) + cuenta(kCGEventOtherMouseDown);
    primarios = cuenta(kCGEventLeftMouseDown);
}

// Los números de ventana de la barra vienen del mismo proceso. Se verifica la
// posición del clic en el momento del evento, antes de que se oculte la pregunta.
static bool sobreBarra(CGPoint p) {
    NSWindow *barra = [NSApp windowWithWindowNumber:ff.barra];
    if (!barra.isVisible || ![barra isKindOfClass:NSPanel.class]) return false;
    return NSPointInRect(NSMakePoint(p.x, CGDisplayBounds(CGMainDisplayID()).size.height - p.y), barra.frame);
}

static CGEventRef entrada(CGEventTapProxy proxy, CGEventType tipo, CGEventRef evento, void *contexto) {
    (void)proxy;
    (void)contexto;
    if (tipo == kCGEventTapDisabledByTimeout || tipo == kCGEventTapDisabledByUserInput) {
        ff.fallo = FF_MONITOR;
        return evento;
    }
    bool esc = tipo == kCGEventKeyDown && CGEventGetIntegerValueField(evento, kCGKeyboardEventKeycode) == kVK_Escape;
    if (esc && CGEventGetIntegerValueField(evento, kCGKeyboardEventAutorepeat)) return evento;
    bool aceptar = tipo == kCGEventLeftMouseDown && ff.fase == FF_REVISAR && sobreBarra(CGEventGetLocation(evento));
    ff_intervenir(esc, tipo == kCGEventMouseMoved, aceptar);
    return evento;
}

static int ff_abrir(bool control) {
    requiereControl = control;
    if (control && (!AXIsProcessTrusted() || !CGPreflightListenEventAccess())) return FF_PERMISO;
    if (!control) return FF_OK;
    CGEventMask mascara = CGEventMaskBit(kCGEventKeyDown) | CGEventMaskBit(kCGEventFlagsChanged) |
        CGEventMaskBit(kCGEventLeftMouseDown) | CGEventMaskBit(kCGEventRightMouseDown) |
        CGEventMaskBit(kCGEventOtherMouseDown) | CGEventMaskBit(kCGEventScrollWheel) |
        CGEventMaskBit(kCGEventMouseMoved) | CGEventMaskBit(kCGEventLeftMouseDragged) |
        CGEventMaskBit(kCGEventRightMouseDragged) | CGEventMaskBit(kCGEventOtherMouseDragged);
    escucha = CGEventTapCreate(kCGSessionEventTap, kCGHeadInsertEventTap, kCGEventTapOptionListenOnly,
                               mascara, entrada, NULL);
    if (!escucha) return FF_MONITOR;
    fuente = CFMachPortCreateRunLoopSource(NULL, escucha, 0);
    if (!fuente) return FF_MONITOR;
    CFRunLoopAddSource(CFRunLoopGetMain(), fuente, kCFRunLoopCommonModes);
    CGEventTapEnable(escucha, true);
    return CGEventTapIsEnabled(escucha) ? FF_OK : FF_MONITOR;
}

static void ff_cerrar(void) {
    if (fuente) {
        CFRunLoopRemoveSource(CFRunLoopGetMain(), fuente, kCFRunLoopCommonModes);
        CFRelease(fuente);
        fuente = NULL;
    }
    if (escucha) {
        CFMachPortInvalidate(escucha);
        CFRelease(escucha);
        escucha = NULL;
    }
    [guia orderOut:nil];
    guia = nil;
    programa = nil;
    ventanaAX = botonAX = nil;
    requiereControl = false;
}

static int ff_entrada(void) {
    if (requiereControl && (!escucha || !CGEventTapIsEnabled(escucha) || !AXIsProcessTrusted())) return FF_MONITOR;
    if (ff.fase == FF_HABILITAR) return FF_OK;
    if (requiereControl && IsSecureEventInputEnabled()) return FF_PROTEGIDO;
    // Un evento todavía en la cola del tap también invalida el objetivo.
    if ((!ff.escape && cuenta(kCGEventKeyDown) != teclas) || cuenta(kCGEventScrollWheel) != rueda ||
        cuenta(kCGEventRightMouseDown) + cuenta(kCGEventOtherMouseDown) != secundarios ||
        cuenta(kCGEventLeftMouseDown) - primarios > (ff.fase == FF_REVISAR ? 1u : 0u))
        return FF_PERSONA;
    return FF_OK;
}

static bool elemento(id e) { return e && CFGetTypeID((__bridge CFTypeRef)e) == AXUIElementGetTypeID(); }

static id atributoAX(id e, CFStringRef nombre) {
    if (!elemento(e)) return nil;
    CFTypeRef v = NULL;
    AXUIElementRef a = (__bridge AXUIElementRef)e;
    AXUIElementSetMessagingTimeout(a, 0.08f);
    if (AXUIElementCopyAttributeValue(a, nombre, &v) != kAXErrorSuccess) return nil;
    return CFBridgingRelease(v);
}

static bool rectanguloAX(id e, CGRect *r) {
    id punto = atributoAX(e, kAXPositionAttribute), tam = atributoAX(e, kAXSizeAttribute);
    return punto && tam && CFGetTypeID((__bridge CFTypeRef)punto) == AXValueGetTypeID() &&
        CFGetTypeID((__bridge CFTypeRef)tam) == AXValueGetTypeID() &&
        AXValueGetValue((__bridge AXValueRef)punto, kAXValueCGPointType, &r->origin) &&
        AXValueGetValue((__bridge AXValueRef)tam, kAXValueCGSizeType, &r->size);
}

// No abrir terminales, diálogos ni gestores de credenciales. En los navegadores
// sólo se admiten botones de la interfaz nativa, nunca de una página.
static bool soportada(NSString *bundle) {
    return bundle && [@[@"com.apple.finder", @"com.apple.Preview", @"com.apple.QuickTimePlayerX",
        @"com.apple.Music", @"com.apple.Safari", @"org.mozilla.firefox", @"com.google.Chrome",
        @"org.videolan.vlc", @"com.apple.Photos", @"com.apple.TextEdit"] containsObject:bundle];
}

static bool comprobarAX(bool inicial) {
    id app = CFBridgingRelease(AXUIElementCreateApplication(programa.processIdentifier));
    id v = atributoAX(app, kAXFocusedWindowAttribute);
    CGRect r;
    if (!elemento(v) || ![atributoAX(v, kAXSubroleAttribute) isEqual:@"AXStandardWindow"] ||
        ![atributoAX(v, kAXModalAttribute) isEqual:@NO] || !rectanguloAX(v, &r) || !CGRectEqualToRect(r, marco))
        return false;
    id foco = atributoAX(app, kAXFocusedUIElementAttribute);
    id rol = atributoAX(foco, kAXRoleAttribute);
    if (!rol || [@[@"AXTextField", @"AXTextArea", @"AXComboBox", @"AXWebArea", @"AXSecureTextField"] containsObject:rol] ||
        [atributoAX(foco, kAXSubroleAttribute) isEqual:@"AXSecureTextField"]) return false;
    if (inicial) ventanaAX = v;
    return [v isEqual:ventanaAX];
}

static CGPoint destino(void) { return CGPointMake(marco.origin.x + ff.x, marco.origin.y + ff.y); }

static int ff_ventana(bool inicial, bool punto) {
    NSArray *lista = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly |
        kCGWindowListExcludeDesktopElements, kCGNullWindowID));
    for (NSDictionary *d in lista) {
        CGRect r;
        NSDictionary *limites = d[(id)kCGWindowBounds];
        if (![limites isKindOfClass:NSDictionary.class] ||
            !CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)limites, &r)) return FF_CAMBIO;
        if ([d[(id)kCGWindowNumber] unsignedIntValue] != ff.ventana) {
            if (punto && [d[(id)kCGWindowAlpha] doubleValue] > 0 && CGRectContainsPoint(r, destino())) return FF_CAMBIO;
            continue;
        }
        pid_t pid = [d[(id)kCGWindowOwnerPID] intValue];
        if (pid <= 0 || pid == getpid() || [d[(id)kCGWindowLayer] intValue] != 0 ||
            r.size.width != ff.ancho || r.size.height != ff.alto) return FF_VENTANA;
        if (inicial) {
            marco = r;
            programa = [NSRunningApplication runningApplicationWithProcessIdentifier:pid];
            contar();
        }
        if (!programa || programa.terminated || programa.processIdentifier != pid || !CGRectEqualToRect(marco, r))
            return FF_CAMBIO;
        if (requiereControl) {
            if (!programa.active || !soportada(programa.bundleIdentifier)) return FF_VENTANA;
            if ((inicial || punto) && !comprobarAX(inicial)) return FF_PROTEGIDO;
        }
        if (punto) {
            uint32_t n = 0;
            CGDirectDisplayID monitor;
            if (CGGetDisplaysWithPoint(destino(), 1, &monitor, &n) != kCGErrorSuccess || !n) return FF_CAMBIO;
        }
        return FF_OK;
    }
    return FF_CAMBIO;
}

static int ff_mostrar(void) {
    CGPoint p = destino();
    NSRect r = NSMakeRect(p.x - 24, CGDisplayBounds(CGMainDisplayID()).size.height - p.y - 24, 48, 48);
    guia = [[NSPanel alloc] initWithContentRect:r styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                                         backing:NSBackingStoreBuffered defer:NO];
    guia.contentView = [[T4AroFreefall alloc] initWithFrame:NSMakeRect(0, 0, 48, 48)];
    guia.opaque = NO;
    guia.hasShadow = NO;
    guia.backgroundColor = NSColor.clearColor;
    guia.ignoresMouseEvents = YES;
    guia.hidesOnDeactivate = NO;
    guia.releasedWhenClosed = NO;
    guia.level = NSStatusWindowLevel;
    guia.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorFullScreenAuxiliary;
    [guia orderFrontRegardless];
    return guia.visible ? FF_OK : FF_DIBUJO;
}

static int ff_identificar(bool final) {
    CGPoint p = destino();
    AXUIElementRef encontrado = NULL;
    id sistema = CFBridgingRelease(AXUIElementCreateSystemWide());
    if (!sistema || AXUIElementCopyElementAtPosition((__bridge AXUIElementRef)sistema, p.x, p.y, &encontrado)
            != kAXErrorSuccess) return FF_PROTEGIDO;
    id e = CFBridgingRelease(encontrado);
    // Algunas aplicaciones exponen el icono o rótulo como hijo del botón.
    id rolInicial = atributoAX(e, kAXRoleAttribute);
    if ([rolInicial isEqual:@"AXStaticText"] || [rolInicial isEqual:@"AXImage"]) e = atributoAX(e, kAXParentAttribute);
    pid_t pid;
    CGRect r;
    if (!elemento(e) || AXUIElementGetPid((__bridge AXUIElementRef)e, &pid) != kAXErrorSuccess ||
        pid != programa.processIdentifier || ![atributoAX(e, kAXRoleAttribute) isEqual:@"AXButton"] ||
        ![atributoAX(e, kAXEnabledAttribute) isEqual:@YES] || ![atributoAX(e, kAXWindowAttribute) isEqual:ventanaAX] ||
        !rectanguloAX(e, &r) || !CGRectContainsPoint(r, p) || !CGRectContainsRect(marco, r)) return FF_PROTEGIDO;
    CFArrayRef acciones = NULL;
    if (AXUIElementCopyActionNames((__bridge AXUIElementRef)e, &acciones) != kAXErrorSuccess) return FF_PROTEGIDO;
    NSArray *nombres = CFBridgingRelease(acciones);
    if (![nombres containsObject:(__bridge NSString *)kAXPressAction]) return FF_PROTEGIDO;
    id padre = atributoAX(e, kAXParentAttribute);
    for (int i = 0; i < 12 && padre && ![padre isEqual:ventanaAX]; i++) {
        id rol = atributoAX(padre, kAXRoleAttribute);
        if (!rol || ![@[@"AXGroup", @"AXSplitGroup", @"AXToolbar", @"AXScrollArea", @"AXRadioGroup"]
                containsObject:rol]) return FF_PROTEGIDO;
        padre = atributoAX(padre, kAXParentAttribute);
    }
    if (![padre isEqual:ventanaAX]) return FF_PROTEGIDO;
    NSString *s = atributoAX(e, kAXTitleAttribute);
    if (!s || ([s isKindOfClass:NSString.class] && !s.length)) s = atributoAX(e, kAXDescriptionAttribute);
    if (![s isKindOfClass:NSString.class] || [s containsString:@"\0"]) return FF_PROTEGIDO;
    int nombre = ff_boton(s.UTF8String);
    if (nombre < 10) return FF_PROTEGIDO;
    if (final) {
        if (![e isEqual:botonAX] || !CGRectEqualToRect(r, marcoBoton)) return FF_CAMBIO;
    } else {
        botonAX = e;
        marcoBoton = r;
    }
    return nombre;
}

static int ff_apretar(void) {
    if (cuenta(kCGEventLeftMouseDown) - primarios != 1) return FF_FALTA_CLIC;
    if (!programa.active || !elemento(botonAX) || IsSecureEventInputEnabled()) return FF_CAMBIO;
    return AXUIElementPerformAction((__bridge AXUIElementRef)botonAX, kAXPressAction) == kAXErrorSuccess ? FF_OK : FF_INCIERTO;
}
