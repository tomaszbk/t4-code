// AppKit entrega el menú en el hilo de la ventana. Los callbacks de avisos
// vuelven a ese hilo antes de cambiar el estado que consulta Blood.
#import <AppKit/AppKit.h>
#import <UserNotifications/UserNotifications.h>
#import <objc/runtime.h>
#import "../src/avisos.h"

static NSStatusItem *icono;
static NSMenuItem *salida;
static id<NSApplicationDelegate> anterior;
static int accion, permiso;
static NSData *toque;
static UNUserNotificationCenter *centro;
static BOOL habilitados, conSonido;
static NSUInteger consulta;
static NSTimeInterval revisar;

@interface T4Avisos : NSObject <NSApplicationDelegate, UNUserNotificationCenterDelegate>
@end
static T4Avisos *adaptador;

@implementation T4Avisos
- (void)abrir:(id)sender { (void)sender; accion = T4_ABRIR; }
- (void)salir:(id)sender { (void)sender; accion = T4_SALIR; }

// ui.app no distingue la cruz de Cmd+Q. Con bandeja, interceptar sólo Salir
// (menú, atajo y Dock) y el clic en el Dock. El resto sigue en el delegado de ui.
- (NSApplicationTerminateReply)applicationShouldTerminate:(NSApplication *)app {
    [self salir:app];
    return NSTerminateCancel;
}
- (BOOL)applicationShouldHandleReopen:(NSApplication *)app hasVisibleWindows:(BOOL)visible {
    (void)visible;
    [self abrir:app];
    return NO;
}
- (BOOL)respondsToSelector:(SEL)s { return [super respondsToSelector:s] || [anterior respondsToSelector:s]; }
- (id)forwardingTargetForSelector:(SEL)s {
    return [anterior respondsToSelector:s] ? anterior : [super forwardingTargetForSelector:s];
}

- (void)userNotificationCenter:(UNUserNotificationCenter *)c
        didReceiveNotificationResponse:(UNNotificationResponse *)r
        withCompletionHandler:(void (^)(void))fin {
    (void)c;
    if ([r.actionIdentifier isEqual:UNNotificationDefaultActionIdentifier]) {
        NSData *clave = [r.notification.request.identifier dataUsingEncoding:NSUTF8StringEncoding];
        dispatch_async(dispatch_get_main_queue(), ^{ if (habilitados) toque = clave; });
    }
    fin();
}

- (void)userNotificationCenter:(UNUserNotificationCenter *)c
        willPresentNotification:(UNNotification *)aviso
        withCompletionHandler:(void (^)(UNNotificationPresentationOptions))fin {
    (void)c;
    dispatch_async(dispatch_get_main_queue(), ^{
        UNNotificationPresentationOptions op = UNNotificationPresentationOptionBanner | UNNotificationPresentationOptionList;
        if (conSonido && aviso.request.content.sound) op |= UNNotificationPresentationOptionSound;
        fin(habilitados ? op : 0);
    });
}
@end

static void bandeja(BOOL activar) {
    if (!activar && icono) {
        [NSStatusBar.systemStatusBar removeStatusItem:icono];
        if (NSApp.delegate == adaptador) NSApp.delegate = anterior;
        salida.target = anterior;
        salida.action = NSSelectorFromString(@"cmdQuit:");
        anterior = nil;
        icono = nil;
        salida = nil;
    }
    if (!activar || icono || !NSApp.delegate) return;
    NSStatusItem *item = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
    if (!item.button) {
        if (item) [NSStatusBar.systemStatusBar removeStatusItem:item];
        return;
    }
    item.button.title = @"T4";
    NSMenu *menu = [[NSMenu alloc] initWithTitle:@"T4"];
    [menu addItemWithTitle:@"Open T4" action:@selector(abrir:) keyEquivalent:@""].target = adaptador;
    [menu addItem:NSMenuItem.separatorItem];
    [menu addItemWithTitle:@"Quit T4" action:@selector(salir:) keyEquivalent:@""].target = adaptador;
    item.menu = menu;
    icono = item;
    anterior = NSApp.delegate;
    NSApp.delegate = adaptador;
    for (NSMenuItem *x in NSApp.mainMenu.itemArray.firstObject.submenu.itemArray) {
        if (x.target == anterior && sel_isEqual(x.action, NSSelectorFromString(@"cmdQuit:"))) {
            salida = x;
            x.target = adaptador;
            x.action = @selector(salir:);
            break;
        }
    }
}

static void consultar(BOOL pedir) {
    NSUInteger vuelta = ++consulta;
    revisar = NSProcessInfo.processInfo.systemUptime + 15;
    [centro getNotificationSettingsWithCompletionHandler:^(UNNotificationSettings *a) {
        dispatch_async(dispatch_get_main_queue(), ^{
            if (consulta != vuelta) return;
            if (pedir && a && a.authorizationStatus == UNAuthorizationStatusNotDetermined) {
                [centro requestAuthorizationWithOptions:(UNAuthorizationOptionAlert | UNAuthorizationOptionSound)
                    completionHandler:^(BOOL si, NSError *error) {
                        dispatch_async(dispatch_get_main_queue(), ^{
                            if (consulta == vuelta) permiso = error ? T4_SIN_AVISOS : si ? 0 : T4_DENEGADO;
                        });
                    }];
            } else {
                permiso = !a ? T4_SIN_AVISOS : (a.authorizationStatus == UNAuthorizationStatusAuthorized ||
                    a.authorizationStatus == UNAuthorizationStatusProvisional) ? 0 : T4_DENEGADO;
            }
        });
    }];
}

int32_t t4_mac_escritorio(int32_t modo) {
    @autoreleasepool {
        if (!adaptador && (modo <= 0 || modo == T4_SONIDO)) return 0;
        if (!adaptador) adaptador = [T4Avisos new];
        bandeja(modo != T4_FIN && (modo & T4_BANDEJA));
        conSonido = (modo & T4_SONIDO) != 0;
        if (modo == T4_FIN || !(modo & T4_AVISOS)) {
            permiso = 0;
            if (habilitados) {
                consulta++;
                habilitados = NO;
                centro.delegate = nil;
                toque = nil;
            }
        } else {
            // +currentNotificationCenter lanza una excepción en un binario sin .app.
            if (!habilitados && NSBundle.mainBundle.bundleIdentifier.length &&
                [NSBundle.mainBundle.bundlePath.pathExtension isEqual:@"app"]) {
                centro = UNUserNotificationCenter.currentNotificationCenter;
                centro.delegate = adaptador;
                habilitados = centro != nil;
                revisar = 0;
            }
            if (!habilitados) permiso = T4_SIN_AVISOS;
            else if ((modo & T4_PEDIR) || NSProcessInfo.processInfo.systemUptime >= revisar)
                consultar((modo & T4_PEDIR) != 0);
        }
        int estado = accion | permiso | (icono.visible ? T4_ICONO : 0) | (toque ? T4_TOQUE : 0);
        accion = 0;
        return estado;
    }
}

void t4_mac_aviso(const uint8_t *clave, uint64_t n, const uint8_t *titulo, uint64_t ancho, const uint8_t *texto, uint64_t largo, int32_t sonido) {
    @autoreleasepool {
        if (!n) { if (sonido) NSBeep(); return; }
        NSString *ident = [[NSString alloc] initWithBytes:clave length:n encoding:NSUTF8StringEncoding];
        if (!ident.length || !centro) return;
        if (!ancho) {
            [centro removePendingNotificationRequestsWithIdentifiers:@[ident]];
            [centro removeDeliveredNotificationsWithIdentifiers:@[ident]];
            return;
        }
        if (!habilitados || permiso) return;
        UNMutableNotificationContent *contenido = [UNMutableNotificationContent new];
        contenido.title = [[NSString alloc] initWithBytes:titulo length:ancho encoding:NSUTF8StringEncoding];
        contenido.body = [[NSString alloc] initWithBytes:texto length:largo encoding:NSUTF8StringEncoding];
        if (sonido && conSonido) contenido.sound = UNNotificationSound.defaultSound;
        [centro addNotificationRequest:[UNNotificationRequest requestWithIdentifier:ident content:contenido trigger:nil] withCompletionHandler:nil];
    }
}

uint64_t t4_mac_toque_aviso(uint8_t *sale, uint64_t espacio) {
    NSUInteger n = toque.length;
    if (n > espacio) n = 0;
    if (n) [toque getBytes:sale length:n];
    toque = nil;
    return n;
}
