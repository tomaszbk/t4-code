// Compilar sólo este archivo. No se crea NSApplication ni se consulta el
// centro de notificaciones de la sesión. Los retiros llegan al doble local.
#import "avisos.m"
#include <assert.h>

@interface CentroDePrueba : NSObject
@property(nonatomic, copy) NSArray *pendientes, *entregados;
@end
@implementation CentroDePrueba
- (void)removePendingNotificationRequestsWithIdentifiers:(NSArray *)ids { self.pendientes = ids; }
- (void)removeDeliveredNotificationsWithIdentifiers:(NSArray *)ids { self.entregados = ids; }
@end

int main(void) {
    @autoreleasepool {
        assert(!NSApp && !centro);
        assert(t4_mac_escritorio(0) == 0);
        assert(!(t4_mac_escritorio(T4_BANDEJA) & T4_ICONO));
        [adaptador abrir:nil];
        assert(t4_mac_escritorio(0) == T4_ABRIR);
        assert(t4_mac_escritorio(0) == 0);
        assert([adaptador applicationShouldTerminate:(id)[NSObject new]] == NSTerminateCancel);
        assert(t4_mac_escritorio(0) == T4_SALIR);
        [adaptador salir:nil];
        assert(t4_mac_escritorio(0) == T4_SALIR);
        toque = [@"abc" dataUsingEncoding:NSUTF8StringEncoding];
        uint8_t datos[3];
        assert(t4_mac_toque_aviso(datos, 3) == 3 && !memcmp(datos, "abc", 3));
        assert(!t4_mac_toque_aviso(datos, 3));
        toque = [@"invalido" dataUsingEncoding:NSUTF8StringEncoding];
        assert(!t4_mac_toque_aviso(datos, 3) && !toque);
        CentroDePrueba *falso = [CentroDePrueba new];
        centro = (id)falso;
        permiso = T4_DENEGADO;
        habilitados = YES;
        t4_mac_aviso(datos, 3, (const uint8_t *)"Thread completed", 16, (const uint8_t *)"Alert", 5, 1);
        t4_mac_aviso(datos, 3, NULL, 0, NULL, 0, 0);
        assert([falso.pendientes isEqual:@[@"abc"]] && [falso.entregados isEqual:@[@"abc"]]);
        habilitados = NO;
        centro = nil;
        assert(!t4_mac_escritorio(T4_FIN) && !NSApp);
    }
    return 0;
}
