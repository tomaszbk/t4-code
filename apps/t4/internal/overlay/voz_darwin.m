//go:build darwin && !ios && cgo

// Native floating voice and annotation session for macOS, ported from T4 Blood (mac/voz.m).
// Go keeps the draft, the transcripts and the lifecycle. This file owns the panels, the
// microphone, ScreenCaptureKit and the MP4 writer, and talks JSON through the functions
// at the end. Panels and history live on main. The microphone and images have queues.
#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import "pantallas_darwin.h"
#import "voz_darwin.h"
#import <ImageIO/ImageIO.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#include <fcntl.h>
#include <os/lock.h>
#include <sys/stat.h>
#include <unistd.h>

static int64_t reloj(void) {
    return CMTimeConvertScale(CMClockGetTime(CMClockGetHostTimeClock()), 16000, kCMTimeRoundingMethod_Default).value;
}

static NSString *cadena(id s) { return [s isKindOfClass:NSString.class] ? s : @""; }

// El directorio abierto queda fijado durante la sesión. Ningún nombre de archivo viene del JSON.
@interface T4Carpeta : NSObject
@property (nonatomic, readonly) NSString *ruta;
- (instancetype)initConRuta:(NSString *)ruta;
- (NSString *)guardar:(NSData *)datos extension:(NSString *)ext;
@end

@implementation T4Carpeta {
    int _fd;
    NSString *_ruta;
}
- (instancetype)initConRuta:(NSString *)ruta {
    if ((self = [super init])) {
        _fd = -1;
        if (!ruta.isAbsolutePath || [ruta containsString:@"\0"]) return nil;
        _fd = open(ruta.fileSystemRepresentation, O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW);
        if (_fd < 0) return nil;
        struct stat info;
        if (fstat(_fd, &info) != 0 || info.st_uid != geteuid() || (info.st_mode & 0077)) return nil;
        _ruta = [ruta copy];
    }
    return self;
}
- (void)dealloc { if (_fd >= 0) close(_fd); }
- (NSString *)guardar:(NSData *)datos extension:(NSString *)ext {
    if (!datos.length) return nil;
    NSString *archivo = [NSUUID.UUID.UUIDString stringByAppendingPathExtension:ext];
    int fd = openat(_fd, archivo.UTF8String, O_CREAT | O_EXCL | O_WRONLY | O_CLOEXEC | O_NOFOLLOW, 0600);
    if (fd < 0) return nil;
    const uint8_t *p = datos.bytes;
    size_t faltan = datos.length;
    while (faltan) {
        ssize_t n = write(fd, p, faltan);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) break;
        faltan -= n;
        p += n;
    }
    if (close(fd) != 0 || faltan) {
        unlinkat(_fd, archivo.UTF8String, 0);
        return nil;
    }
    return [_ruta stringByAppendingPathComponent:archivo];
}
@end

// En la cola de imágenes se escribe directamente desde el cuadro ya verificado.
// Los tiempos son los del reloj de captura aunque el codificador salte cuadros.
@interface T4Video : NSObject
@property (nonatomic, copy) NSString *ruta;
@property (nonatomic) int64_t inicio;
- (BOOL)agregar:(CGImageRef)imagen ms:(int64_t)ms;
- (void)terminar:(int64_t)ms completo:(void (^)(BOOL))completo;
- (void)cancelar;
@end

@implementation T4Video {
    AVAssetWriter *_archivo;
    AVAssetWriterInput *_entrada;
    AVAssetWriterInputPixelBufferAdaptor *_pixeles;
    int64_t _ultimo;
    BOOL _fallo, _escrito;
}
- (BOOL)abrir:(CGImageRef)imagen {
    CGFloat x = CGImageGetWidth(imagen), y = CGImageGetHeight(imagen);
    CGFloat escala = MIN(1., 1280. / MAX(x, y));
    NSInteger w = MAX(2, 2 * lround(x * escala / 2)), h = MAX(2, 2 * lround(y * escala / 2));
    NSURL *url = [NSURL fileURLWithPath:_ruta];
    _archivo = [AVAssetWriter assetWriterWithURL:url fileType:AVFileTypeMPEG4 error:NULL];
    if (!_archivo) return NO;
    NSDictionary *ajustes = @{ AVVideoCodecKey:AVVideoCodecTypeH264, AVVideoWidthKey:@(w), AVVideoHeightKey:@(h),
        AVVideoCompressionPropertiesKey:@{AVVideoAverageBitRateKey:@420000, AVVideoExpectedSourceFrameRateKey:@10,
                                         AVVideoMaxKeyFrameIntervalKey:@40, AVVideoAllowFrameReorderingKey:@NO} };
    _entrada = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo outputSettings:ajustes];
    _entrada.expectsMediaDataInRealTime = YES;
    NSDictionary *atributos = @{ (id)kCVPixelBufferPixelFormatTypeKey:@(kCVPixelFormatType_32BGRA),
        (id)kCVPixelBufferWidthKey:@(w), (id)kCVPixelBufferHeightKey:@(h), (id)kCVPixelBufferCGBitmapContextCompatibilityKey:@YES };
    _pixeles = [AVAssetWriterInputPixelBufferAdaptor assetWriterInputPixelBufferAdaptorWithAssetWriterInput:_entrada
                                                                            sourcePixelBufferAttributes:atributos];
    if (![_archivo canAddInput:_entrada]) return NO;
    [_archivo addInput:_entrada];
    if (![_archivo startWriting]) return NO;
    [_archivo startSessionAtSourceTime:kCMTimeZero];
    return _pixeles.pixelBufferPool != NULL;
}

- (BOOL)escribir:(CGImageRef)imagen ms:(int64_t)ms {
    if (!_archivo && ![self abrir:imagen]) return NO;
    if (_archivo.status != AVAssetWriterStatusWriting) return NO;
    if (_escrito && (ms <= _ultimo || !_entrada.readyForMoreMediaData)) return YES;
    CVPixelBufferRef buffer = NULL;
    if (CVPixelBufferPoolCreatePixelBuffer(NULL, _pixeles.pixelBufferPool, &buffer) != kCVReturnSuccess) return NO;
    BOOL ok = NO;
    if (CVPixelBufferLockBaseAddress(buffer, 0) == kCVReturnSuccess) {
        size_t w = CVPixelBufferGetWidth(buffer), h = CVPixelBufferGetHeight(buffer);
        CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGContextRef c = CGBitmapContextCreate(CVPixelBufferGetBaseAddress(buffer), w, h, 8,
            CVPixelBufferGetBytesPerRow(buffer), rgb, kCGBitmapByteOrder32Little | (CGBitmapInfo)kCGImageAlphaNoneSkipFirst);
        CGColorSpaceRelease(rgb);
        if (c) {
            CGFloat x = CGImageGetWidth(imagen), y = CGImageGetHeight(imagen);
            CGFloat escala = MIN(w / x, h / y);
            CGContextSetRGBFillColor(c, 0, 0, 0, 1);
            CGContextFillRect(c, CGRectMake(0,0,w,h));
            CGContextDrawImage(c, CGRectMake((w-x*escala)/2, (h-y*escala)/2, x*escala, y*escala), imagen);
            CGContextRelease(c);
            ok = YES;
        }
        CVPixelBufferUnlockBaseAddress(buffer, 0);
    }
    if (ok) ok = [_pixeles appendPixelBuffer:buffer withPresentationTime:CMTimeMake(ms, 1000)];
    CVPixelBufferRelease(buffer);
    if (ok) { _escrito = YES; _ultimo = ms; }
    return ok;
}
- (BOOL)agregar:(CGImageRef)imagen ms:(int64_t)ms {
    if (_fallo || ![self escribir:imagen ms:ms]) { _fallo = YES; return NO; }
    struct stat st;
    return stat(_ruta.fileSystemRepresentation, &st) || st.st_size < 45000000;
}
- (void)cancelar {
    if (_archivo.status == AVAssetWriterStatusWriting) [_archivo cancelWriting];
    unlink(_ruta.fileSystemRepresentation);
}
- (void)terminar:(int64_t)ms completo:(void (^)(BOOL))completo {
    if (_fallo || !_escrito || _archivo.status != AVAssetWriterStatusWriting) {
        [self cancelar];
        completo(NO);
        return;
    }
    [_archivo endSessionAtSourceTime:CMTimeMake(MAX(ms, _ultimo + 1), 1000)];
    [_entrada markAsFinished];
    [_archivo finishWritingWithCompletionHandler:^{
        struct stat st;
        const char *ruta = self->_ruta.fileSystemRepresentation;
        BOOL ok = self->_archivo.status == AVAssetWriterStatusCompleted && !chmod(ruta, 0600) &&
            !stat(ruta, &st) && st.st_size > 0 && st.st_size <= 50000000;
        if (!ok) unlink(ruta);
        completo(ok);
    }];
}
@end

#include "voz_pcm.h"

@interface T4Frases : NSObject
@property (copy) void (^frase)(NSData *, int64_t);
@property (nonatomic) double nivel;
- (void)recibir:(const int16_t *)pcm cantidad:(NSUInteger)n desde:(int64_t)muestra;
- (void)vaciar;
@end

static void entregarPCM(void *contexto, const int16_t *pcm, size_t n, int64_t desde) {
    T4Frases *receptor = (__bridge T4Frases *)contexto;
    receptor.frase([NSData dataWithBytes:pcm length:n * sizeof(int16_t)], desde);
}

@implementation T4Frases {
    T4FrasePCM _audio;
}
- (void)recibir:(const int16_t *)pcm cantidad:(NSUInteger)n desde:(int64_t)muestra {
    t4_pcm_recibir(&_audio, pcm, n, muestra, (__bridge void *)self, entregarPCM);
    self.nivel = _audio.nivel;
}
- (void)vaciar {
    t4_pcm_vaciar(&_audio, (__bridge void *)self, entregarPCM);
}
@end

API_AVAILABLE(macos(14.2))
@interface T4Micro : NSObject <AVCaptureAudioDataOutputSampleBufferDelegate>
@property (copy) void (^evento)(NSDictionary *);
@property (nonatomic) int64_t inicio;
@property (atomic) double nivel;
@property (atomic) int64_t ultima;
@property (nonatomic, strong) T4Carpeta *carpeta;
- (void)iniciar;
- (void)detener:(BOOL)guardar alTerminar:(dispatch_block_t)fin;
@end

@implementation T4Micro {
    dispatch_queue_t _cola;
    AVCaptureSession *_captura;
    AVAudioConverter *_conversor;
    AVCaptureAudioDataOutput *_salida;
    T4Frases *_frases;
    BOOL _listo;
}
- (instancetype)init {
    if ((self = [super init])) _cola = dispatch_queue_create("t4.voz.micro", DISPATCH_QUEUE_SERIAL);
    return self;
}
- (void)avisar:(NSDictionary *)evento {
    dispatch_async(dispatch_get_main_queue(), ^{ self.evento(evento); });
}
- (void)apagar:(BOOL)guardar {
    [NSNotificationCenter.defaultCenter removeObserver:self];
    [_salida setSampleBufferDelegate:nil queue:NULL];
    _salida = nil;
    [_captura stopRunning];
    _captura = nil;
    _conversor = nil;
    if (guardar) [_frases vaciar];
    _frases = nil;
    self.nivel = 0;
    _listo = NO;
}
- (void)detener:(BOOL)guardar alTerminar:(dispatch_block_t)fin {
    dispatch_async(_cola, ^{
        [self apagar:guardar];
        if (!guardar) self.carpeta = nil;
        if (fin) dispatch_async(dispatch_get_main_queue(), fin);
    });
}
- (void)fallo {
    [self apagar:YES];
    [self avisar:@{@"tipo":@"error", @"texto":@"Microphone unavailable. Check your input device or type a note."}];
}
- (void)interrumpida:(NSNotification *)aviso {
    dispatch_async(_cola, ^{
        if (aviso.object == self->_captura) [self fallo];
    });
}
- (void)prepararFrases {
    _frases = [T4Frases new];
    __weak T4Micro *debil = self;
    _frases.frase = ^(NSData *pcm, int64_t desde) {
        T4Micro *micro = debil;
        NSString *ruta = [micro.carpeta guardar:pcm extension:@"pcm"];
        [micro avisar:ruta ? @{@"tipo":@"audio", @"ruta":ruta, @"desde":@(desde)}
            : @{@"tipo":@"error", @"texto":@"Could not save the recording."}];
    };
}
- (void)iniciar {
    dispatch_async(_cola, ^{
        if (self->_captura) return;
        AVCaptureDevice *dispositivo = [AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeAudio];
        NSError *error = nil;
        AVCaptureDeviceInput *entrada = dispositivo ? [AVCaptureDeviceInput deviceInputWithDevice:dispositivo error:&error] : nil;
        if (!entrada) {
            [self avisar:@{@"tipo":@"error", @"texto":error.localizedDescription ?: @"No input device. Choose a microphone in Sound settings."}];
            return;
        }
        AVCaptureSession *captura = [AVCaptureSession new];
        AVCaptureAudioDataOutput *salida = [AVCaptureAudioDataOutput new];
        // Capturar en el formato del dispositivo. Algunos controladores no admiten
        // imponer 16 kHz desde AVCaptureAudioDataOutput.
        if (![captura canAddInput:entrada]) { [self fallo]; return; }
        [captura addInput:entrada];
        if (![captura canAddOutput:salida]) { [self fallo]; return; }
        [captura addOutput:salida];
        self->_captura = captura;
        self->_salida = salida;
        [self prepararFrases];
        [salida setSampleBufferDelegate:self queue:self->_cola];
        [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(interrumpida:)
                                                  name:AVCaptureSessionRuntimeErrorNotification object:captura];
        [captura startRunning];
        if (!captura.isRunning) { [self fallo]; return; }
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC), self->_cola, ^{
            if (self->_salida == salida && !self->_listo) [self fallo];
        });
    });
}
// Un conversor por formato para mantener la fase y el filtro entre bloques.
- (NSData *)pcm16:(CMSampleBufferRef)buffer formato:(CMAudioFormatDescriptionRef)formato {
    const AudioStreamBasicDescription *a = CMAudioFormatDescriptionGetStreamBasicDescription(formato);
    CMItemCount muestras = CMSampleBufferGetNumSamples(buffer);
    if (!a || a->mFormatID != kAudioFormatLinearPCM || !isfinite(a->mSampleRate) ||
        a->mSampleRate < 8000 || a->mSampleRate > 384000 || !a->mChannelsPerFrame ||
        a->mChannelsPerFrame > 32 || muestras <= 0 || muestras > a->mSampleRate) return nil;
    AVAudioFormat *entrada = [[AVAudioFormat alloc] initWithStreamDescription:a];
    if (!entrada) return nil;
    AVAudioPCMBuffer *datos = [[AVAudioPCMBuffer alloc] initWithPCMFormat:entrada frameCapacity:(AVAudioFrameCount)muestras];
    if (!datos) return nil;
    datos.frameLength = (AVAudioFrameCount)muestras;
    if (CMSampleBufferCopyPCMDataIntoAudioBufferList(buffer, 0, (int32_t)muestras, datos.mutableAudioBufferList) != noErr) return nil;
    if (entrada.commonFormat == AVAudioPCMFormatInt16 && entrada.channelCount == 1 && entrada.sampleRate == 16000)
        return [NSData dataWithBytes:datos.int16ChannelData[0] length:datos.frameLength * sizeof(int16_t)];
    if (![_conversor.inputFormat isEqual:entrada]) {
        AVAudioFormat *destino = [[AVAudioFormat alloc] initWithCommonFormat:AVAudioPCMFormatInt16 sampleRate:16000 channels:1 interleaved:YES];
        _conversor = [[AVAudioConverter alloc] initFromFormat:entrada toFormat:destino];
        if (!_conversor) return nil;
    }
    AVAudioFrameCount capacidad = (AVAudioFrameCount)ceil(muestras * 16000.0 / entrada.sampleRate) + 128;
    AVAudioPCMBuffer *salida = [[AVAudioPCMBuffer alloc] initWithPCMFormat:_conversor.outputFormat frameCapacity:capacidad];
    if (!salida) return nil;
    __block BOOL entregado = NO;
    AVAudioConverterOutputStatus estado = [_conversor convertToBuffer:salida error:NULL
        withInputFromBlock:^AVAudioBuffer *(AVAudioPacketCount cantidad, AVAudioConverterInputStatus *status) {
            (void)cantidad;
            if (entregado) { *status = AVAudioConverterInputStatus_NoDataNow; return nil; }
            entregado = YES;
            *status = AVAudioConverterInputStatus_HaveData;
            return datos;
        }];
    if (estado == AVAudioConverterOutputStatus_Error) return nil;
    return [NSData dataWithBytes:salida.int16ChannelData[0] length:salida.frameLength * sizeof(int16_t)];
}

- (void)captureOutput:(AVCaptureOutput *)salida didOutputSampleBuffer:(CMSampleBufferRef)buffer
       fromConnection:(AVCaptureConnection *)conexion {
    (void)conexion;
    if (salida != _salida || !CMSampleBufferDataIsReady(buffer)) return;
    CMAudioFormatDescriptionRef formato = CMSampleBufferGetFormatDescription(buffer);
    NSData *pcm = formato ? [self pcm16:buffer formato:formato] : nil;
    if (!pcm) { [self fallo]; return; }
    size_t n = pcm.length;
    if (!n) return;
    self.ultima = reloj();
    if (!_listo) {
        _listo = YES;
        [self avisar:@{@"tipo":@"listoMicro"}];
    }
    int64_t ahora = reloj(), inicio = ahora - (int64_t)n / 2;
    CMTime pts = CMSampleBufferGetPresentationTimeStamp(buffer);
    CMClockRef origen = _captura.synchronizationClock;
    if (origen && CMTIME_IS_NUMERIC(pts)) {
        CMTime t = CMSyncConvertTime(pts, origen, CMClockGetHostTimeClock());
        if (CMTIME_IS_NUMERIC(t)) {
            int64_t s = CMTimeConvertScale(t, 16000, kCMTimeRoundingMethod_Default).value;
            if (s <= ahora && s >= ahora - 32000) inicio = s;
        }
    }
    [_frases recibir:pcm.bytes cantidad:n / 2 desde:MAX(0, inicio - _inicio)];
    self.nivel = _frases.nivel;
}
@end

// Los gestores de contraseñas no se ofrecen y pausan la captura de una pantalla entera.
static BOOL esGestor(NSString *nombre, NSString *identificador) {
    NSString *s = [[[nombre.lowercaseString componentsSeparatedByCharactersInSet:
        NSCharacterSet.alphanumericCharacterSet.invertedSet] componentsJoinedByString:@""]
        stringByAppendingFormat:@" %@", identificador.lowercaseString];
    for (NSString *clave in @[@"1password", @"onepassword", @"keepass", @"bitwarden", @"dashlane",
                               @"lastpass", @"protonpass", @"proton.pass", @"protonmail.pass",
                               @"keychainaccess", @"passwords", @"securityagent"]) {
        if ([s containsString:clave]) return YES;
    }
    return NO;
}

// La captura de ventana usa siempre el filtro independiente de ScreenCaptureKit.
// El rectángulo de Quartz sirve para ubicar el lápiz y verificar la identidad y el tamaño.
API_AVAILABLE(macos(14.2))
@interface T4Fuente : NSObject
@property (nonatomic, strong) SCContentFilter *filtro;
@property (nonatomic) CGWindowID ventana;
@property (nonatomic) pid_t pid;
@property (nonatomic) CGDirectDisplayID pantalla;
@property (nonatomic) CGRect monitor, zona;
@property (nonatomic, copy) NSString *nombre;
@property (atomic) BOOL cancelada;
- (CGRect)marco;
@end

@implementation T4Fuente
- (CGRect)marco {
    if (self.cancelada) return CGRectNull;
    if (!_ventana) {
        if (!_pantalla || !CGDisplayIsActive(_pantalla) || !CGRectEqualToRect(_monitor, CGDisplayBounds(_pantalla)) ||
            CGRectIsEmpty(_zona) || !CGRectContainsRect(_monitor, _zona)) return CGRectNull;
    }
    CGWindowListOption opciones = _ventana ? kCGWindowListOptionIncludingWindow :
        (kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements);
    NSArray *lista = CFBridgingRelease(CGWindowListCopyWindowInfo(opciones, _ventana));
    if (!lista) return CGRectNull;
    for (NSDictionary *d in lista) {
        pid_t pid = [d[(id)kCGWindowOwnerPID] intValue];
        CGRect r = CGRectZero;
        NSDictionary *limites = d[(id)kCGWindowBounds];
        if (!limites || !CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)limites, &r)) continue;
        if (_ventana) {
            if ([d[(id)kCGWindowNumber] unsignedIntValue] != _ventana || pid != _pid ||
                ![d[(id)kCGWindowIsOnscreen] boolValue] || [d[(id)kCGWindowLayer] intValue] != 0) return CGRectNull;
        } else if (!CGRectIntersectsRect(_zona, r)) continue;
        NSString *bundle = [NSRunningApplication runningApplicationWithProcessIdentifier:pid].bundleIdentifier;
        if (esGestor(cadena(d[(id)kCGWindowOwnerName]), bundle) ||
            ([bundle isEqual:@"com.apple.systempreferences"] && [d[(id)kCGWindowName] isEqual:@"Passwords"])) return CGRectNull;
        if (_ventana) return r;
    }
    return _ventana ? CGRectNull : _zona;
}
@end

API_AVAILABLE(macos(14.2))
static SCStreamConfiguration *ajustes(T4Fuente *fuente, CGRect marco) {
    if (CGRectIsEmpty(marco) || !isfinite(marco.size.width) || !isfinite(marco.size.height)) return nil;
    if (!fuente.ventana && (!CGRectContainsRect(fuente.monitor, marco) || !CGRectEqualToRect(fuente.zona, marco))) return nil;
    SCStreamConfiguration *c = [SCStreamConfiguration new];
    if (!fuente.ventana) c.sourceRect = CGRectOffset(marco, -fuente.monitor.origin.x, -fuente.monitor.origin.y);
    c.showsCursor = NO;
    c.includeChildWindows = NO;
    c.ignoreShadowsSingleWindow = YES;
    c.ignoreGlobalClipSingleWindow = YES;
    c.scalesToFit = YES;
    c.shouldBeOpaque = YES;
    CGFloat escala = MIN(2.0, 1600.0 / MAX(marco.size.width, marco.size.height));
    c.width = MAX(2, 2 * lround(marco.size.width * escala / 2));
    c.height = MAX(2, 2 * lround(marco.size.height * escala / 2));
    return c;
}

// Los trazos se pintan tanto en el panel transparente como en el PNG, en puntos con
// origen superior izquierdo. La barra, el marco y el panel nunca entran en la captura.
typedef NS_ENUM(NSInteger, T4Herramienta) { T4Puntero, T4Lapiz, T4Flecha, T4Caja, T4Recorte, T4Marcar };

// Rojo, ámbar, verde, azul y blanco.
enum { COLORES = 5 };
static const unsigned paleta[COLORES] = {0xff3640, 0xffb020, 0x2bc47d, 0x3a8bff, 0xffffff};

@interface T4Trazo : NSObject
@property (nonatomic) T4Herramienta tipo;
@property (nonatomic) NSInteger color;
@property (nonatomic, strong) NSMutableArray<NSValue *> *puntos;
- (void)pintar:(CGContextRef)c;
@end

static CGRect entre(CGPoint a, CGPoint b) {
    return CGRectMake(MIN(a.x,b.x), MIN(a.y,b.y), fabs(b.x-a.x), fabs(b.y-a.y));
}

@implementation T4Trazo
- (void)pintar:(CGContextRef)c {
    CGPoint a = _puntos.firstObject.pointValue, b = _puntos.lastObject.pointValue;
    CGContextSetLineWidth(c, 3.5);
    CGContextSetLineCap(c, kCGLineCapRound);
    CGContextSetLineJoin(c, kCGLineJoinRound);
    unsigned rgb = paleta[_color];
    CGContextSetRGBStrokeColor(c, ((rgb >> 16) & 255) / 255.0, ((rgb >> 8) & 255) / 255.0, (rgb & 255) / 255.0, 1);
    if (_tipo == T4Marcar) {
        CGRect r = entre(a, b);
        if (r.size.width >= 16 && r.size.height >= 16) {
            CGContextSetRGBStrokeColor(c, 1, 1, 1, 0.92);
            CGContextSetLineWidth(c, 6);
            CGContextStrokeRect(c, r);
            CGContextSetRGBStrokeColor(c, ((rgb >> 16) & 255) / 255.0, ((rgb >> 8) & 255) / 255.0, (rgb & 255) / 255.0, 1);
            CGContextSetLineWidth(c, 3.5);
            CGContextStrokeRect(c, r);
        } else {
            CGRect aro = CGRectMake(a.x - 20, a.y - 20, 40, 40);
            CGContextSetRGBStrokeColor(c, 1, 1, 1, 0.92);
            CGContextSetLineWidth(c, 6.5);
            CGContextStrokeEllipseInRect(c, aro);
            CGContextSetRGBStrokeColor(c, ((rgb >> 16) & 255) / 255.0, ((rgb >> 8) & 255) / 255.0, (rgb & 255) / 255.0, 1);
            CGContextSetLineWidth(c, 3.5);
            CGContextStrokeEllipseInRect(c, aro);
        }
        return;
    }
    if (_tipo == T4Caja || _tipo == T4Recorte) {
        if (_tipo == T4Recorte) {
            CGContextClearRect(c, entre(a,b));
            CGContextSetRGBStrokeColor(c, 0.25, 0.85, 1, 1);
            CGContextSetLineWidth(c, 2);
        }
        CGContextStrokeRect(c, entre(a,b));
        return;
    }
    CGContextMoveToPoint(c, a.x, a.y);
    for (NSValue *p in _puntos) CGContextAddLineToPoint(c, p.pointValue.x, p.pointValue.y);
    if (_tipo == T4Flecha) {
        CGFloat angulo = atan2(b.y - a.y, b.x - a.x);
        CGFloat largo = MIN(18, 0.45 * hypot(b.y - a.y, b.x - a.x));
        for (int lado = -1; lado <= 1; lado += 2) {
            CGContextMoveToPoint(c, b.x, b.y);
            CGContextAddLineToPoint(c, b.x - largo * cos(angulo + lado * 0.55), b.y - largo * sin(angulo + lado * 0.55));
        }
    }
    CGContextStrokePath(c);
}
@end

static NSData *codificar(CGImageRef imagen, BOOL png) {
    if (!imagen) return nil;
    NSMutableData *datos = [NSMutableData data];
    CGImageDestinationRef salida = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)datos,
        png ? CFSTR("public.png") : CFSTR("public.jpeg"), 1, NULL);
    if (!salida) return nil;
    NSDictionary *opciones = png ? nil : @{(id)kCGImageDestinationLossyCompressionQuality:@0.9};
    CGImageDestinationAddImage(salida, imagen, (__bridge CFDictionaryRef)opciones);
    BOOL ok = CGImageDestinationFinalize(salida);
    CFRelease(salida);
    return ok ? datos : nil;
}

@interface T4Instante : NSObject
@property (nonatomic) int64_t ms, hasta;
@property (nonatomic) CGPoint puntero;
@property (nonatomic) CGRect marco;
@property (nonatomic) CGWindowID ventana;
@property (nonatomic, strong) NSData *jpeg;
@property (nonatomic, strong) id cuadro; // CGImage transitoria, nunca se guarda en el historial
@property (nonatomic, copy) NSArray<T4Trazo *> *tinta;
@property (nonatomic) BOOL usada;
- (NSData *)pngConTrazos:(NSArray<T4Trazo *> *)trazos marcar:(BOOL)marcar;
@end

@implementation T4Instante
- (NSData *)pngConTrazos:(NSArray<T4Trazo *> *)trazos marcar:(BOOL)marcar {
    if (!_jpeg || CGRectIsEmpty(_marco)) return nil;
    CGImageSourceRef fuente = CGImageSourceCreateWithData((__bridge CFDataRef)_jpeg, NULL);
    if (!fuente) return nil;
    CGImageRef imagen = CGImageSourceCreateImageAtIndex(fuente, 0, NULL);
    CFRelease(fuente);
    if (!imagen) return nil;
    size_t w = CGImageGetWidth(imagen), h = CGImageGetHeight(imagen);
    CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef c = CGBitmapContextCreate(NULL, w, h, 8, 0, rgb, (CGBitmapInfo)kCGImageAlphaNoneSkipLast);
    CGColorSpaceRelease(rgb);
    if (!c) { CGImageRelease(imagen); return nil; }
    CGContextDrawImage(c, CGRectMake(0,0,w,h), imagen);
    CGImageRelease(imagen);
    CGContextTranslateCTM(c, 0, h);
    CGContextScaleCTM(c, w / _marco.size.width, -(CGFloat)h / _marco.size.height);
    if (marcar && CGRectContainsPoint(_marco, _puntero)) {
        CGRect aro = CGRectMake(_puntero.x - _marco.origin.x - 11, _puntero.y - _marco.origin.y - 11, 22, 22);
        CGContextSetRGBStrokeColor(c, 1, 1, 1, 0.9);
        CGContextSetLineWidth(c, 5);
        CGContextStrokeEllipseInRect(c, aro);
        CGContextSetRGBStrokeColor(c, 0.98, 0.16, 0.2, 1);
        CGContextSetLineWidth(c, 3);
        CGContextStrokeEllipseInRect(c, aro);
    }
    for (T4Trazo *trazo in trazos) [trazo pintar:c];
    CGImageRef final = CGBitmapContextCreateImage(c);
    CGContextRelease(c);
    NSData *png = codificar(final, YES);
    if (final) CGImageRelease(final);
    return png;
}
@end

// La memoria y el tiempo son límites independientes. Un pedido tardío jamás provoca
// una foto actual ni cruza el comienzo de una selección o el hueco de una pausa.
@interface T4Historial : NSObject
@property (nonatomic, readonly) NSMutableArray<T4Instante *> *fotos;
- (void)agregar:(T4Instante *)foto;
- (T4Instante *)en:(int64_t)ms;
@end
@implementation T4Historial {
    NSUInteger _bytes;
}
- (instancetype)init {
    if ((self = [super init])) _fotos = [NSMutableArray array];
    return self;
}
- (void)agregar:(T4Instante *)foto {
    foto.hasta = foto.ms + 800;
    _bytes += foto.jpeg.length;
    [_fotos addObject:foto];
    while (_fotos.count > 96 || _bytes > 32 * 1024 * 1024 || foto.ms - _fotos.firstObject.ms > 30000) {
        _bytes -= _fotos.firstObject.jpeg.length;
        [_fotos removeObjectAtIndex:0];
        if (!_fotos.count) break;
    }
}
- (T4Instante *)en:(int64_t)ms {
    for (T4Instante *foto in _fotos.reverseObjectEnumerator) {
        if (foto.ms <= ms) return ms <= foto.hasta ? foto : nil;
    }
    return nil;
}
@end

// Paneles no activadores: nunca son la ventana principal de la aplicación.
@interface T4PanelVoz : NSPanel
@property (nonatomic) BOOL teclado;
@end
@implementation T4PanelVoz
- (BOOL)canBecomeKeyWindow { return _teclado; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

// Los dos aceptan teclado sin activar T4: la barra para las notas y la tinta para sus atajos.
static T4PanelVoz *panel(BOOL barra, NSRect r) {
    T4PanelVoz *p = [[T4PanelVoz alloc] initWithContentRect:r
        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    p.teclado = YES;
    p.releasedWhenClosed = NO;
    p.hidesOnDeactivate = NO;
    p.floatingPanel = YES;
    p.becomesKeyOnlyIfNeeded = barra;
    p.movableByWindowBackground = barra;
    p.opaque = NO;
    p.hasShadow = barra;
    p.backgroundColor = NSColor.clearColor;
    p.level = NSStatusWindowLevel + (barra ? 1 : 0);
    p.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
        NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorIgnoresCycle;
    return p;
}

@interface T4Lienzo : NSView
@property (nonatomic) T4Herramienta herramienta;
@property (nonatomic) NSInteger color;
@property (nonatomic, strong) NSMutableArray<T4Trazo *> *trazos;
@property (nonatomic, strong) T4Trazo *actual;
@property (copy) void (^cambio)(void);
@property (copy) void (^recortar)(CGRect);
@property (copy) void (^marcar)(CGPoint punto, CGRect caja);
/// Teclas: P, R, A eligen la herramienta, 1 a 5 el color, Retroceso borra y Escape la suelta.
@property (copy) BOOL (^tecla)(NSString *, BOOL comando);
@end

@implementation T4Lienzo
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstMouse:(NSEvent *)evento { (void)evento; return YES; }
- (BOOL)acceptsFirstResponder { return YES; }
- (void)keyDown:(NSEvent *)evento {
    if (!self.tecla(evento.charactersIgnoringModifiers.lowercaseString, NO)) [super keyDown:evento];
}
- (BOOL)performKeyEquivalent:(NSEvent *)evento {
    NSEventModifierFlags teclas = evento.modifierFlags & NSEventModifierFlagDeviceIndependentFlagsMask;
    return (teclas & NSEventModifierFlagCommand) && self.tecla(evento.charactersIgnoringModifiers.lowercaseString, YES);
}
- (void)resetCursorRects { [self addCursorRect:self.bounds cursor:NSCursor.crosshairCursor]; }
- (void)drawRect:(NSRect)r {
    (void)r;
    CGContextRef c = NSGraphicsContext.currentContext.CGContext;
    CGContextClearRect(c, self.bounds);
    if (_herramienta == T4Recorte) {
        CGContextSetRGBFillColor(c, 0.01, 0.02, 0.05, 0.42);
        CGContextFillRect(c, self.bounds);
    } else {
        // Casi transparente para que el panel reciba el primer clic en toda el área.
        CGContextSetRGBFillColor(c, 0, 0, 0, 0.005);
        CGContextFillRect(c, self.bounds);
        CGContextSetRGBStrokeColor(c, 0.25, 0.85, 1, 0.9);
        CGContextSetLineWidth(c, 2);
        CGContextStrokeRect(c, CGRectInset(self.bounds, 1, 1));
    }
    for (T4Trazo *trazo in _trazos) [trazo pintar:c];
    [_actual pintar:c];
}
- (void)mouseDown:(NSEvent *)evento {
    if (!_herramienta || _trazos.count >= 64) return;
    _actual = [T4Trazo new];
    _actual.tipo = _herramienta;
    _actual.color = _color;
    // Con el lápiz elegido, Mayúsculas encuadra y Opción traza una flecha.
    if (_herramienta == T4Lapiz) {
        if (evento.modifierFlags & NSEventModifierFlagShift) _actual.tipo = T4Caja;
        else if (evento.modifierFlags & NSEventModifierFlagOption) _actual.tipo = T4Flecha;
    }
    _actual.puntos = [NSMutableArray array];
    [self mouseDragged:evento];
    self.cambio();
}
- (void)mouseDragged:(NSEvent *)evento {
    if (!_actual) return;
    NSPoint p = [self convertPoint:evento.locationInWindow fromView:nil];
    p.x = MAX(0, MIN(p.x, self.bounds.size.width));
    p.y = MAX(0, MIN(p.y, self.bounds.size.height));
    NSMutableArray *puntos = _actual.puntos;
    if (_actual.tipo != T4Lapiz && puntos.count > 1) [puntos removeLastObject];
    if (puntos.count < 4096) [puntos addObject:[NSValue valueWithPoint:p]];
    self.needsDisplay = YES;
}
- (void)mouseUp:(NSEvent *)evento {
    if (!_actual) return;
    [self mouseDragged:evento];
    T4Trazo *trazo = _actual;
    _actual = nil;
    CGPoint a = trazo.puntos.firstObject.pointValue;
    if (trazo.tipo == T4Recorte) {
        CGRect r = entre(a, trazo.puntos.lastObject.pointValue);
        if (r.size.width >= 24 && r.size.height >= 24) self.recortar(r);
    } else if (trazo.tipo == T4Marcar) {
        CGRect r = entre(a, trazo.puntos.lastObject.pointValue);
        if (self.marcar) self.marcar(a, (r.size.width >= 16 && r.size.height >= 16) ? r : CGRectZero);
    } else {
        for (NSValue *v in trazo.puntos) {
            if (hypot(v.pointValue.x - a.x, v.pointValue.y - a.y) > 4) {
                [_trazos addObject:trazo];
                break;
            }
        }
    }
    self.needsDisplay = YES;
    self.cambio();
}
@end

// Una escala discreta muestra la amplitud real sin animar cuando no hay audio.
@interface T4NivelVoz : NSView
@property (nonatomic) NSInteger barras;
@end
@implementation T4NivelVoz
- (void)drawRect:(NSRect)r {
    (void)r;
    for (int i = 0; i < 8; i++) {
        [(i < _barras ? NSColor.systemGreenColor : NSColor.tertiaryLabelColor) setFill];
        CGFloat alto = 4 + 1.25 * i;
        [[NSBezierPath bezierPathWithRoundedRect:NSMakeRect(4*i, (16-alto)/2, 2.5, alto) xRadius:1.2 yRadius:1.2] fill];
    }
}
@end

@interface T4FondoVoz : NSView
@end

static NSColor *colorVoz(unsigned rgb) {
    return [NSColor colorWithSRGBRed:((rgb >> 16) & 255) / 255.0 green:((rgb >> 8) & 255) / 255.0
        blue:(rgb & 255) / 255.0 alpha:1];
}

// La barra usa las mismas superficies que el compositor de T4.
@interface T4BotonVoz : NSButton
@property (nonatomic, strong) NSTrackingArea *zona;
@property (nonatomic) BOOL sobre;
@end
@implementation T4BotonVoz
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (_zona) [self removeTrackingArea:_zona];
    _zona = [[NSTrackingArea alloc] initWithRect:NSZeroRect
        options:NSTrackingActiveAlways | NSTrackingMouseEnteredAndExited | NSTrackingInVisibleRect owner:self userInfo:nil];
    [self addTrackingArea:_zona];
}
- (void)mouseEntered:(NSEvent *)e { (void)e; _sobre = YES; self.needsDisplay = YES; }
- (void)mouseExited:(NSEvent *)e { (void)e; _sobre = NO; self.needsDisplay = YES; }
- (void)drawRect:(NSRect)r {
    BOOL aceptar = self.action == @selector(terminar:);
    if (aceptar || (_sobre && self.enabled) || self.state == NSControlStateValueOn) {
        CGFloat alpha = _sobre ? 0.14 : 0.09;
        BOOL grabando = self.action == @selector(grabar:) && self.state == NSControlStateValueOn;
        [[(grabando ? NSColor.systemRedColor : NSColor.labelColor) colorWithAlphaComponent:grabando ? 0.16 : alpha] setFill];
        CGFloat radio = NSWidth(self.bounds) == NSHeight(self.bounds) ? NSHeight(self.bounds) / 2 : 7;
        [[NSBezierPath bezierPathWithRoundedRect:self.bounds xRadius:radio yRadius:radio] fill];
    }
    [super drawRect:r];
}
@end
@interface T4BotonColor : NSButton
@end
@implementation T4BotonColor
- (void)drawRect:(NSRect)r {
    (void)r;
    CGFloat fuerza = self.enabled ? 1 : 0.35;
    if (self.state == NSControlStateValueOn) {
        [[NSColor.labelColor colorWithAlphaComponent:0.8 * fuerza] setStroke];
        NSBezierPath *aro = [NSBezierPath bezierPathWithOvalInRect:NSInsetRect(self.bounds, 2, 2)];
        aro.lineWidth = 1.5;
        [aro stroke];
    }
    NSBezierPath *punto = [NSBezierPath bezierPathWithOvalInRect:NSInsetRect(self.bounds, 5, 5)];
    [[colorVoz(paleta[self.tag]) colorWithAlphaComponent:fuerza] setFill];
    [punto fill];
    [[NSColor.labelColor colorWithAlphaComponent:0.25] setStroke];
    [punto stroke];
}
@end
@implementation T4FondoVoz
- (BOOL)isFlipped { return YES; }
- (BOOL)mouseDownCanMoveWindow { return YES; }
@end

static NSTextField *etiqueta(NSView *padre, NSRect r, NSString *s, CGFloat tam, BOOL fuerte) {
    NSTextField *t = [NSTextField labelWithString:s];
    t.frame = r;
    t.font = [NSFont systemFontOfSize:tam weight:fuerte ? NSFontWeightSemibold : NSFontWeightRegular];
    t.textColor = fuerte ? NSColor.labelColor : NSColor.secondaryLabelColor;
    t.lineBreakMode = NSLineBreakByTruncatingTail;
    t.maximumNumberOfLines = 1;
    t.toolTip = s;
    [padre addSubview:t];
    return t;
}

static NSButton *boton(NSView *padre, NSRect r, NSString *texto, NSString *simbolo, NSString *ayuda, id destino, SEL accion) {
    NSButton *b = [[T4BotonVoz alloc] initWithFrame:r];
    b.target = destino;
    b.action = accion;
    b.title = texto;
    b.font = [NSFont systemFontOfSize:12 weight:NSFontWeightMedium];
    b.bordered = NO;
    b.contentTintColor = NSColor.secondaryLabelColor;
    b.toolTip = ayuda;
    b.accessibilityLabel = ayuda;
    if (simbolo) {
        b.image = [NSImage imageWithSystemSymbolName:simbolo accessibilityDescription:ayuda];
        b.symbolConfiguration = [NSImageSymbolConfiguration configurationWithPointSize:13 weight:NSFontWeightRegular];
        b.imagePosition = texto.length ? NSImageLeading : NSImageOnly;
        if (!b.image) { b.title = texto.length ? texto : ayuda; b.imagePosition = NSNoImage; }
    }
    [padre addSubview:b];
    return b;
}

static NSScrollView *lectura(NSView *padre, NSRect r) {
    NSScrollView *vista = [[NSScrollView alloc] initWithFrame:r];
    vista.hasVerticalScroller = YES;
    vista.drawsBackground = NO;
    vista.autohidesScrollers = YES;
    NSTextView *texto = [[NSTextView alloc] initWithFrame:(NSRect){NSZeroPoint, vista.contentSize}];
    texto.editable = NO;
    texto.drawsBackground = NO;
    texto.richText = NO;
    texto.font = [NSFont systemFontOfSize:13];
    texto.textColor = NSColor.labelColor;
    texto.textContainer.widthTracksTextView = YES;
    texto.verticallyResizable = YES;
    texto.autoresizingMask = NSViewWidthSizable;
    texto.maxSize = NSMakeSize(CGFLOAT_MAX, CGFLOAT_MAX);
    vista.documentView = texto;
    [padre addSubview:vista];
    return vista;
}

static void mostrarTexto(NSScrollView *vista, NSString *s, BOOL seguir) {
    NSTextView *t = vista.documentView;
    if ([t.string isEqual:s]) return;
    BOOL alPie = NSMaxY(vista.contentView.bounds) >= NSHeight(t.bounds) - 12;
    t.string = s;
    NSString *muestra = s.length > 800 ? [s substringToIndex:800] : s;
    NSRect texto = [muestra boundingRectWithSize:NSMakeSize(NSWidth(vista.frame) - 30, 150)
        options:NSStringDrawingUsesLineFragmentOrigin attributes:@{NSFontAttributeName:t.font}];
    [vista setFrameSize:NSMakeSize(NSWidth(vista.frame), MIN(seguir ? 128 : 90, MAX(23, ceil(NSHeight(texto)) + 8)))];
    [t.layoutManager ensureLayoutForTextContainer:t.textContainer];
    if (!seguir || alPie) [t scrollRangeToVisible:NSMakeRange(seguir ? s.length : 0, 0)];
}

// Todo se encola en main y Go lo retira desde su propia tarea.
static os_unfair_lock candado = OS_UNFAIR_LOCK_INIT;
static NSMutableArray<NSData *> *novedades;

static NSData *codificarEvento(NSString *sesion, int64_t ms, NSDictionary *campos) {
    NSMutableDictionary *d = [campos mutableCopy];
    d[@"sesion"] = sesion;
    d[@"ms"] = @(ms);
    NSData *json = [NSJSONSerialization dataWithJSONObject:d options:0 error:NULL];
    return json.length <= 65536 ? json : nil;
}
static BOOL encolar(NSString *sesion, int64_t ms, NSDictionary *campos) {
    NSData *json = codificarEvento(sesion, ms, campos);
    if (!json.length) return NO;
    NSData *perdida = codificarEvento(sesion, ms, @{@"tipo":@"error", @"texto":@"Some voice events could not be delivered."});
    os_unfair_lock_lock(&candado);
    if (!novedades) novedades = [NSMutableArray array];
    if (novedades.count >= 1024) {
        [novedades removeObjectsInRange:NSMakeRange(0, 2)];
        [novedades addObject:perdida];
    }
    [novedades addObject:json];
    os_unfair_lock_unlock(&candado);
    return YES;
}
static void olvidarNovedades(void) {
    os_unfair_lock_lock(&candado);
    [novedades removeAllObjects];
    os_unfair_lock_unlock(&candado);
}

enum { ANCHO = 496 };
API_AVAILABLE(macos(14.2))
@interface T4Voz : NSObject {
    NSString *_sesion;
    int64_t _inicio;
    BOOL _sinMicro, _cerrada, _pausa, _terminando, _finMicro, _fin, _listoMicro, _falloMicro;
    T4Carpeta *_carpeta;
    T4Micro *_micro;
    T4PanelVoz *_barra, *_panelTinta, *_panelMarca;
    T4Lienzo *_lienzo, *_lienzoMarca;
    CGRect _marcoMarca;
    CGDirectDisplayID _dispMarca;
    BOOL _ctrlActivo;
    NSTextField *_estadoMicro, *_agente, *_notas, *_entrada, *_aviso, *_destino;
    NSButton *_grabar, *_pausar, *_compartir, *_foto, *_deshacer, *_borrar, *_listo, *_anotar;
    NSArray<NSButton *> *_herramientas, *_colores;
    NSScrollView *_respuesta, *_selector;
    T4Video *_video;
    id _cuadro;
    BOOL _grabarAlCompartir, _fotoAlCompartir, _guardandoVideo;
    T4Herramienta _dibujarAlCompartir;
    NSUInteger _numeroVideo;
    NSInteger _color;
    BOOL _oscuro, _ubicada, _eligiendo, _directa, _comparte, _ocupada;
    NSArray *_opciones;
    T4Fuente *_fuente;
    T4Historial *_historial;
    T4Instante *_dibujo;
    NSString *_bloqueo;
    NSTimer *_intervalo, *_revelar, *_medir;
    T4NivelVoz *_nivel;
    dispatch_queue_t _imagenes;
    NSUInteger _guardando, _seleccion, _turno;
    NSMutableOrderedSet<NSString *> *_pedidos;
}
- (instancetype)initConOrden:(NSDictionary *)d;
- (void)abrir;
- (void)cerrar;
- (void)orden:(NSDictionary *)d;
- (BOOL)emitir:(NSDictionary *)d;
- (void)actualizar;
- (void)soltarPantalla:(BOOL)olvidar;
- (void)capturar;
- (void)guardarTinta;
- (void)cambioTinta;
- (void)finalizar;
- (void)grabar:(id)sender;
- (void)fotografiar:(id)sender;
- (void)usarHerramienta:(T4Herramienta)tipo;
@end

@implementation T4Voz
- (instancetype)initConOrden:(NSDictionary *)d {
    if ((self = [super init])) {
        _inicio = reloj();
        _sesion = cadena(d[@"sesion"]);
        _sinMicro = [d[@"sinMicro"] boolValue];
        _oscuro = !d[@"oscuro"] || [d[@"oscuro"] boolValue];
        NSString *ruta = cadena(d[@"carpeta"]);
        if (![ruta.lastPathComponent isEqual:_sesion]) return nil;
        _carpeta = [[T4Carpeta alloc] initConRuta:ruta];
        if (!_carpeta) return nil;
        _imagenes = dispatch_queue_create("t4.voz.imagenes", DISPATCH_QUEUE_SERIAL);
        _historial = [T4Historial new];
        _pedidos = [NSMutableOrderedSet orderedSet];
    }
    return self;
}
- (int64_t)ms { return (reloj() - _inicio) / 16; }
- (BOOL)emitir:(NSDictionary *)d { return !_cerrada && encolar(_sesion, self.ms, d); }
- (void)error:(NSString *)texto {
    if (_cerrada) return;
    _aviso.stringValue = texto;
    _aviso.toolTip = texto;
    [self actualizar];
    [self emitir:@{@"tipo":@"error", @"texto":texto}];
}

- (void)aplicarTema {
    _barra.appearance = [NSAppearance appearanceNamed:_oscuro ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua];
    CALayer *f = _barra.contentView.layer;
    f.backgroundColor = colorVoz(_oscuro ? 0x181a1f : 0xfcfcfd).CGColor;
    f.borderColor = colorVoz(_oscuro ? 0x30323b : 0xe0e2e8).CGColor;
    _agente.textColor = colorVoz(_oscuro ? 0x669fe8 : 0x2f62c4);
    _listo.contentTintColor = colorVoz(_oscuro ? 0xdfe2e8 : 0x23252b);
    if (_listoMicro && !_pausa) _estadoMicro.textColor = colorVoz(_oscuro ? 0x4cc38a : 0x1f7a56);
}

- (void)armarBarra {
    _barra = panel(YES, NSMakeRect(0,0,ANCHO,40));
    _barra.title = @"T4 Annotate";
    T4FondoVoz *f = [[T4FondoVoz alloc] initWithFrame:_barra.contentView.bounds];
    f.wantsLayer = YES;
    f.layer.cornerRadius = 12;
    f.layer.masksToBounds = YES;
    f.layer.borderWidth = 1;
    _barra.contentView = f;
    NSTextField *asa = etiqueta(f, NSMakeRect(9,10,15,19), @"⠿", 14, NO);
    asa.toolTip = @"Drag to move";
    _nivel = [[T4NivelVoz alloc] initWithFrame:NSMakeRect(27,12,32,16)];
    [f addSubview:_nivel];
    _estadoMicro = etiqueta(f, NSMakeRect(66,11,112,18), @"Starting…", 12, NO);
    _notas = etiqueta(f, NSMakeRect(180,11,92,18), @"", 12, NO);
    _grabar = boton(f, NSMakeRect(276,6,28,28), @"", @"record.circle", @"Record screen", self, @selector(grabar:));
    _compartir = boton(f, NSMakeRect(307,6,72,28), @"Screen…", nil, @"Choose a window, display or area", self, @selector(compartir:));
    CGFloat x = ANCHO - 96;
    _pausar = boton(f, NSMakeRect(x,6,28,28), @"", @"pause.fill", @"Pause recording", self, @selector(pausar:));
    boton(f, NSMakeRect(x+31,6,28,28), @"", @"xmark", @"Discard session", self, @selector(cancelar:));
    _listo = boton(f, NSMakeRect(x+62,6,28,28), @"", @"checkmark", @"Finish and add to draft", self, @selector(terminar:));

    _foto = boton(f, NSMakeRect(8,40,28,28), @"", @"camera", @"Take a screenshot", self, @selector(fotografiar:));
    NSMutableArray *lapices = [NSMutableArray array];
    NSArray *iconos = @[@"pencil.tip", @"rectangle", @"arrow.up.right"];
    NSArray *ayudas = @[@"Draw freehand (P). Hold Shift to frame, Option for an arrow", @"Frame an area (R)", @"Draw an arrow (A)"];
    NSInteger tipos[] = {T4Lapiz, T4Caja, T4Flecha};
    for (int i = 0; i < 3; i++) {
        NSButton *b = boton(f, NSMakeRect(40 + 32*i,40,28,28), @"", iconos[i], ayudas[i], self, @selector(dibujar:));
        b.tag = tipos[i];
        [b setButtonType:NSButtonTypePushOnPushOff];
        [lapices addObject:b];
    }
    _herramientas = lapices;
    NSMutableArray *tintas = [NSMutableArray array];
    NSArray *nombres = @[@"Red", @"Amber", @"Green", @"Blue", @"White"];
    for (int i = 0; i < COLORES; i++) {
        NSButton *b = [[T4BotonColor alloc] initWithFrame:NSMakeRect(140 + 21*i,43,22,22)];
        [b setButtonType:NSButtonTypePushOnPushOff];
        b.bordered = NO;
        b.title = @"";
        b.tag = i;
        b.target = self;
        b.action = @selector(colorear:);
        b.toolTip = [NSString stringWithFormat:@"%@ ink (%d)", nombres[i], i + 1];
        b.accessibilityLabel = [nombres[i] stringByAppendingString:@" ink"];
        [f addSubview:b];
        [tintas addObject:b];
    }
    _colores = tintas;
    _deshacer = boton(f, NSMakeRect(250,40,28,28), @"", @"arrow.uturn.backward", @"Undo last stroke (⌘Z)", self, @selector(deshacer:));
    _borrar = boton(f, NSMakeRect(282,40,28,28), @"", @"trash", @"Clear drawing (Delete)", self, @selector(borrar:));
    _destino = etiqueta(f, NSMakeRect(318,45,168,18), @"", 12, NO);

    _entrada = [[NSTextField alloc] initWithFrame:NSMakeRect(13,76,434,23)];
    _entrada.placeholderString = @"Type a note";
    _entrada.font = [NSFont systemFontOfSize:13];
    _entrada.bordered = NO;
    _entrada.drawsBackground = NO;
    _entrada.focusRingType = NSFocusRingTypeNone;
    _entrada.target = self;
    _entrada.action = @selector(anotar:);
    _entrada.cell.sendsActionOnEndEditing = NO;
    [f addSubview:_entrada];
    _anotar = boton(f, NSMakeRect(458,72,28,28), @"", @"arrow.up", @"Add text (Return)", self, @selector(anotar:));
    _agente = etiqueta(f, NSMakeRect(12,0,472,18), @"", 12, NO);
    _aviso = etiqueta(f, NSMakeRect(15,0,466,36), @"", 12, NO);
    _aviso.maximumNumberOfLines = 2;
    _aviso.lineBreakMode = NSLineBreakByWordWrapping;
    _aviso.textColor = NSColor.systemOrangeColor;
    _respuesta = lectura(f, NSMakeRect(10,0,476,98));
    [self aplicarTema];
    [self actualizar];
    NSRect espacio = (NSApp.mainWindow.screen ?: NSScreen.mainScreen).visibleFrame;
    [_barra setFrameOrigin:NSMakePoint(round(NSMidX(espacio)-NSWidth(_barra.frame)/2), NSMaxY(espacio)-NSHeight(_barra.frame)-8)];
    _ubicada = YES;
    [self actualizar];
}

- (void)actualizar {
    if (!_barra) return;
    _pausar.image = [NSImage imageWithSystemSymbolName:(_pausa ? @"play.fill" : @"pause.fill") accessibilityDescription:nil];
    _pausar.accessibilityLabel = _pausar.toolTip = _pausa ? @"Resume recording" : @"Pause recording";
    BOOL libre = !_pausa && !_terminando;
    BOOL activa = _comparte && libre && !_bloqueo;
    // Sin una fuente elegida, dibujar o fotografiar toma la pantalla donde está la barra.
    BOOL puede = activa || (libre && !_fuente && !_eligiendo);
    _compartir.title = _eligiendo ? @"Cancel" : _fuente ? @"Release" : @"Screen…";
    _compartir.enabled = libre;
    _compartir.accessibilityLabel = _compartir.toolTip = _eligiendo ? @"Cancel selection" : _fuente ? @"Stop capturing this screen" : @"Choose a window, display or area";
    BOOL grabando = _video && !_guardandoVideo;
    _grabar.enabled = libre && !_guardandoVideo && !_eligiendo && (!_fuente || activa);
    _grabar.accessibilityLabel = _grabar.toolTip = grabando ? @"Stop recording" : _guardandoVideo ? @"Saving video…" : @"Record screen";
    _grabar.image = [NSImage imageWithSystemSymbolName:grabando ? @"stop.fill" : @"record.circle" accessibilityDescription:_grabar.toolTip];
    _grabar.state = grabando ? NSControlStateValueOn : NSControlStateValueOff;
    _grabar.contentTintColor = grabando ? NSColor.systemRedColor : NSColor.secondaryLabelColor;
    _foto.enabled = puede;
    _deshacer.enabled = _borrar.enabled = activa && _lienzo.trazos.count;
    for (NSButton *b in _herramientas) {
        b.enabled = puede;
        b.state = b.tag == _lienzo.herramienta ? NSControlStateValueOn : NSControlStateValueOff;
        b.contentTintColor = b.state ? NSColor.systemTealColor : NSColor.secondaryLabelColor;
    }
    for (NSButton *b in _colores) {
        b.enabled = libre;
        b.state = b.tag == _color ? NSControlStateValueOn : NSControlStateValueOff;
        b.needsDisplay = YES;
    }
    _destino.stringValue = _eligiendo && !_directa ? (_lienzo.herramienta == T4Recorte ? @"Drag to select an area" : @"Choose what to capture") :
        _fuente ? [NSString stringWithFormat:@"%@ · %@", _pausa || _bloqueo ? @"Paused" : _comparte ? @"Capturing" : @"Checking", _fuente.nombre]
        : @"Hold ^ Control to click/frame";
    _destino.toolTip = _fuente ? [_destino.stringValue stringByAppendingString:@"\nKeep private information out of view."] : _destino.stringValue;
    _destino.textColor = activa ? NSColor.systemGreenColor : NSColor.secondaryLabelColor;
    _agente.hidden = !_agente.stringValue.length;
    CGFloat y = 102;
    if (!_agente.hidden) { [_agente setFrameOrigin:NSMakePoint(12,y)]; y += 20; }
    _aviso.hidden = !_aviso.stringValue.length;
    if (!_aviso.hidden) { [_aviso setFrameOrigin:NSMakePoint(15,y)]; y += 38; }
    if (_selector) { [_selector setFrameOrigin:NSMakePoint(12,y)]; y += NSHeight(_selector.frame) + 5; }
    _respuesta.hidden = ![(NSTextView *)_respuesta.documentView string].length;
    if (!_respuesta.hidden) { [_respuesta setFrameOrigin:NSMakePoint(10,y)]; y += NSHeight(_respuesta.frame) + 4; }
    NSRect rect = _barra.frame;
    CGFloat arriba = NSMaxY(rect);
    rect.size = NSMakeSize(ANCHO, y + 5);
    rect.origin.y = arriba - NSHeight(rect);
    NSRect tope = (_barra.screen ?: NSScreen.mainScreen).visibleFrame;
    rect = t4_en_pantalla(rect, tope, rect.size);
    if (!NSEqualRects(rect, _barra.frame)) [_barra setFrame:rect display:YES];
    if (_ubicada && !_cerrada && !_terminando && !_barra.visible) [_barra orderFrontRegardless];
}

- (void)iniciarMicro {
    if (_sinMicro) {
        _estadoMicro.stringValue = @"Microphone off";
        _estadoMicro.textColor = NSColor.secondaryLabelColor;
        return;
    }
    if (_cerrada || _pausa || _terminando) return;
    _listoMicro = NO;
    if (_falloMicro) { _aviso.stringValue = @""; [self actualizar]; }
    _falloMicro = NO;
    _estadoMicro.stringValue = @"Starting mic…";
    _estadoMicro.textColor = NSColor.labelColor;
    if (!cadena([NSBundle.mainBundle objectForInfoDictionaryKey:@"NSMicrophoneUsageDescription"]).length) {
        _falloMicro = YES;
        _estadoMicro.stringValue = @"Mic unavailable";
        [self error:@"Open the packaged T4 app to use the microphone. You can still type."];
        return;
    }
    AVAuthorizationStatus acceso = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio];
    if (acceso == AVAuthorizationStatusNotDetermined) {
        __weak T4Voz *debil = self;
        [AVCaptureDevice requestAccessForMediaType:AVMediaTypeAudio completionHandler:^(BOOL concedido) {
            (void)concedido;
            dispatch_async(dispatch_get_main_queue(), ^{ [debil iniciarMicro]; });
        }];
    } else if (acceso == AVAuthorizationStatusAuthorized) {
        [_micro iniciar];
    } else {
        _falloMicro = YES;
        _estadoMicro.stringValue = @"Microphone off";
        [self error:@"Allow T4 in Privacy & Security → Microphone, or type a note."];
    }
}
- (void)recibirMicro:(NSDictionary *)d {
    if (_cerrada) return;
    if ([d[@"tipo"] isEqual:@"listoMicro"]) {
        if (_pausa || _terminando) return;
        _falloMicro = NO;
        _listoMicro = YES;
        _estadoMicro.stringValue = @"Listening";
        _estadoMicro.textColor = colorVoz(_oscuro ? 0x4cc38a : 0x1f7a56);
    } else if ([d[@"tipo"] isEqual:@"error"]) {
        _listoMicro = NO;
        _falloMicro = YES;
        _estadoMicro.stringValue = @"Microphone error";
        _estadoMicro.textColor = NSColor.systemOrangeColor;
        [self error:d[@"texto"]];
        return;
    }
    [self emitir:d];
}

- (void)abrir {
    [self armarBarra];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(cancelar:)
        name:NSWindowWillCloseNotification object:_barra];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(cambiaronPantallas:)
        name:NSApplicationDidChangeScreenParametersNotification object:nil];
    _micro = [T4Micro new];
    _micro.inicio = _inicio;
    _micro.carpeta = _carpeta;
    __weak T4Voz *debil = self;
    _micro.evento = ^(NSDictionary *d) { [debil recibirMicro:d]; };
    _medir = [NSTimer scheduledTimerWithTimeInterval:0.06 repeats:YES block:^(NSTimer *timer) {
        (void)timer;
        T4Voz *v = debil;
        if (!v || v->_cerrada) return;
        if (!v->_sinMicro) {
            if (v->_listoMicro && !v->_pausa && reloj() - v->_micro.ultima > 48000) {
                [v->_micro detener:YES alTerminar:nil];
                [v recibirMicro:@{@"tipo":@"error", @"texto":@"Microphone stopped. Pause and resume to reconnect, or type a note."}];
            }
            NSInteger nivel = v->_pausa ? 0 : lround(8 * v->_micro.nivel);
            if (nivel != v->_nivel.barras) {
                v->_nivel.barras = nivel;
                v->_nivel.needsDisplay = YES;
            }
        }
        [v actualizarControl];
    }];
    [self iniciarMicro];
}

- (BOOL)controlPresionado {
    CGEventFlags f = CGEventSourceFlagsState(kCGEventSourceStateCombinedSessionState);
    return (f & kCGEventFlagMaskControl) && !(f & (kCGEventFlagMaskCommand | kCGEventFlagMaskAlternate | kCGEventFlagMaskShift));
}

- (void)ocultarMarca {
    _ctrlActivo = NO;
    _lienzoMarca.actual = nil;
    _lienzoMarca.herramienta = T4Puntero;
    [_panelMarca orderOut:nil];
}

- (void)actualizarControl {
    if (_cerrada || _terminando || _pausa || _eligiendo || (_lienzo && _lienzo.herramienta != T4Puntero)) {
        if (_ctrlActivo) [self ocultarMarca];
        return;
    }
    BOOL ctrl = [self controlPresionado];
    if (ctrl && !_ctrlActivo) {
        NSPoint mouse = NSEvent.mouseLocation;
        NSScreen *pantalla = _barra.screen ?: NSScreen.mainScreen;
        for (NSScreen *s in NSScreen.screens) {
            if (NSPointInRect(mouse, s.frame)) { pantalla = s; break; }
        }
        CGDirectDisplayID disp = [pantalla.deviceDescription[@"NSScreenNumber"] unsignedIntValue];
        CGRect r = disp ? CGDisplayBounds(disp) : CGRectZero;
        if (CGRectIsEmpty(r)) return;
        _dispMarca = disp;
        _marcoMarca = r;
        if (!_panelMarca) {
            _panelMarca = panel(NO, NSMakeRect(0, 0, 1, 1));
            _lienzoMarca = [[T4Lienzo alloc] initWithFrame:_panelMarca.contentView.bounds];
            _lienzoMarca.trazos = [NSMutableArray array];
            _panelMarca.contentView = _lienzoMarca;
            __weak T4Voz *debil = self;
            _lienzoMarca.cambio = ^{};
            _lienzoMarca.tecla = ^BOOL(NSString *tecla, BOOL comando) {
                (void)comando;
                if ([tecla isEqual:@"\x1b"]) { [debil ocultarMarca]; return YES; }
                return NO;
            };
            _lienzoMarca.marcar = ^(CGPoint punto, CGRect caja) { [debil capturarMarcaEn:punto caja:caja]; };
        }
        _lienzoMarca.color = _color;
        _lienzoMarca.herramienta = T4Marcar;
        _panelMarca.ignoresMouseEvents = NO;
        NSRect marco = NSMakeRect(r.origin.x, NSMaxY(NSScreen.screens.firstObject.frame) - CGRectGetMaxY(r), r.size.width, r.size.height);
        [_panelMarca setFrame:marco display:YES];
        [_panelMarca orderFrontRegardless];
        _lienzoMarca.needsDisplay = YES;
        _ctrlActivo = YES;
    } else if (!ctrl && _ctrlActivo && !_lienzoMarca.actual) {
        [self ocultarMarca];
    }
}

- (void)capturarMarcaEn:(CGPoint)punto caja:(CGRect)caja {
    CGDirectDisplayID disp = _dispMarca;
    CGRect marco = _marcoMarca;
    NSInteger color = _color;
    [self ocultarMarca];
    if (_cerrada || _terminando || _pausa || CGRectIsEmpty(marco)) return;
    CGFloat dw = marco.size.width, dh = marco.size.height;
    CGFloat cw = MAX(120, MIN(dw, round(dw * 0.55)));
    CGFloat ch = MAX(120, MIN(dh, round(dh * 0.55)));
    CGRect cropLocal;
    if (!CGRectIsEmpty(caja)) {
        CGFloat padX = MAX(48, round(caja.size.width * 0.25));
        CGFloat padY = MAX(48, round(caja.size.height * 0.25));
        CGFloat rw = MIN(dw, MAX(cw, caja.size.width + 2 * padX));
        CGFloat rh = MIN(dh, MAX(ch, caja.size.height + 2 * padY));
        CGFloat rx = MAX(0, MIN(CGRectGetMidX(caja) - rw * 0.5, dw - rw));
        CGFloat ry = MAX(0, MIN(CGRectGetMidY(caja) - rh * 0.5, dh - rh));
        cropLocal = CGRectMake(round(rx), round(ry), round(rw), round(rh));
    } else {
        CGFloat rx = MAX(0, MIN(punto.x - cw * 0.5, dw - cw));
        CGFloat ry = MAX(0, MIN(punto.y - ch * 0.5, dh - ch));
        cropLocal = CGRectMake(round(rx), round(ry), round(cw), round(ch));
    }
    CGRect cropZona = CGRectMake(marco.origin.x + cropLocal.origin.x,
        marco.origin.y + cropLocal.origin.y, cropLocal.size.width, cropLocal.size.height);
    T4Trazo *marca = [T4Trazo new];
    marca.tipo = T4Marcar;
    marca.color = color;
    if (!CGRectIsEmpty(caja)) {
        marca.puntos = [NSMutableArray arrayWithObjects:
            [NSValue valueWithPoint:NSMakePoint(CGRectGetMinX(caja) - cropLocal.origin.x, CGRectGetMinY(caja) - cropLocal.origin.y)],
            [NSValue valueWithPoint:NSMakePoint(CGRectGetMaxX(caja) - cropLocal.origin.x, CGRectGetMaxY(caja) - cropLocal.origin.y)], nil];
    } else {
        NSPoint rel = NSMakePoint(punto.x - cropLocal.origin.x, punto.y - cropLocal.origin.y);
        marca.puntos = [NSMutableArray arrayWithObjects:[NSValue valueWithPoint:rel], [NSValue valueWithPoint:rel], nil];
    }
    __weak T4Voz *debil = self;
    [self pedirFuentes:^(SCShareableContent *contenido, NSError *error) {
        dispatch_async(dispatch_get_main_queue(), ^{
            T4Voz *voz = debil;
            if (!voz || voz->_cerrada || voz->_terminando) return;
            if (error || !contenido) {
                [voz error:@"Allow T4 in Privacy & Security → Screen & System Audio Recording to capture."];
                return;
            }
            T4Fuente *elegida = nil;
            for (T4Fuente *f in [voz fuentes:contenido]) {
                if (f.pantalla == disp && f.pantalla && !CGRectIsEmpty(f.zona)) { elegida = f; break; }
            }
            if (!elegida) {
                [voz error:@"No display available to capture."];
                return;
            }
            elegida.zona = cropZona;
            T4Instante *foto = [T4Instante new];
            foto.ms = voz.ms;
            dispatch_async(voz->_imagenes, ^{
                NSString *err = [voz leer:elegida en:foto];
                dispatch_async(dispatch_get_main_queue(), ^{
                    if (voz->_cerrada) return;
                    if (err) [voz error:err];
                    else [voz guardar:foto pedido:@"" tinta:@[marca]];
                });
            });
        });
    }];
}

- (NSArray<T4Fuente *> *)fuentes:(SCShareableContent *)contenido {
    NSMutableArray *opciones = [NSMutableArray array];
    NSMutableArray *propias = [NSMutableArray array];
    SCRunningApplication *t4 = nil;
    for (SCRunningApplication *app in contenido.applications) if (app.processID == getpid()) t4 = app;
    for (SCWindow *v in contenido.windows) {
        if (v.owningApplication.processID == getpid() && v.windowLayer == 0 && v.windowID != _barra.windowNumber)
            [propias addObject:v];
    }
    // Excluir por proceso también cubre la superposición de dibujo que aún no existe.
    // Solo se reponen las ventanas normales de T4 presentes al hacer la selección.
    if (t4) for (SCDisplay *pantalla in contenido.displays) {
        NSString *nombre = [NSString stringWithFormat:@"Display %ld", (long)[contenido.displays indexOfObject:pantalla]+1];
        for (NSScreen *s in NSScreen.screens)
            if ([s.deviceDescription[@"NSScreenNumber"] unsignedIntValue] == pantalla.displayID) nombre = s.localizedName;
        for (int area = 1; area >= 0; area--) {
            T4Fuente *f = [T4Fuente new];
            f.filtro = [[SCContentFilter alloc] initWithDisplay:pantalla excludingApplications:@[t4] exceptingWindows:propias];
            f.pantalla = pantalla.displayID;
            f.monitor = CGDisplayBounds(pantalla.displayID);
            f.zona = area ? CGRectZero : f.monitor;
            f.nombre = area ? [@"Area · " stringByAppendingString:nombre] : nombre;
            [opciones addObject:f];
        }
    }
    for (SCWindow *v in contenido.windows) {
        SCRunningApplication *app = v.owningApplication;
        if (!app || !v.isOnScreen || v.windowLayer != 0 || v.windowID == _barra.windowNumber ||
            v.frame.size.width < 32 || v.frame.size.height < 32 || esGestor(app.applicationName, app.bundleIdentifier)) continue;
        T4Fuente *f = [T4Fuente new];
        f.filtro = [[SCContentFilter alloc] initWithDesktopIndependentWindow:v];
        f.ventana = v.windowID;
        f.pid = app.processID;
        f.nombre = (v.title.length ? [NSString stringWithFormat:@"%@ · %@", app.applicationName, v.title] : app.applicationName) ?: @"Window";
        [opciones addObject:f];
        if (opciones.count >= 128) break;
    }
    return opciones;
}

// El selector forma parte del panel. No hay un runModal que detenga la aplicación.
- (void)ofrecer:(NSArray<T4Fuente *> *)opciones {
    if (!opciones.count) {
        [self soltarPantalla:YES];
        [self error:@"No windows or displays to capture were found."];
        return;
    }
    if (_directa) {
        CGDirectDisplayID aqui = [(_barra.screen ?: NSScreen.mainScreen).deviceDescription[@"NSScreenNumber"] unsignedIntValue];
        for (T4Fuente *f in opciones) {
            if (f.pantalla == aqui && f.pantalla && !CGRectIsEmpty(f.zona)) { [self usar:f]; return; }
        }
        _directa = NO;
    }
    _opciones = opciones;
    _aviso.stringValue = @"Keep private information out of view.";
    _aviso.toolTip = _aviso.stringValue;
    _selector = [[NSScrollView alloc] initWithFrame:NSMakeRect(12,0,472,MIN(180, opciones.count * 30))];
    _selector.hasVerticalScroller = YES;
    _selector.drawsBackground = NO;
    NSView *filas = [[NSView alloc] initWithFrame:NSMakeRect(0,0,452,30*opciones.count)];
    for (NSUInteger i = 0; i < opciones.count; i++) {
        T4Fuente *f = opciones[i];
        NSString *nombre = f.ventana ? f.nombre : CGRectIsEmpty(f.zona) ? [f.nombre stringByReplacingOccurrencesOfString:@"Area · " withString:@"Select area on   "]
            : [@"Entire display ·   " stringByAppendingString:f.nombre];
        NSButton *b = boton(filas, NSMakeRect(0,30*(opciones.count-1-i),452,30), nombre, nil, nombre, self, @selector(elegir:));
        b.tag = (NSInteger)i;
        b.alignment = NSTextAlignmentLeft;
        b.cell.lineBreakMode = NSLineBreakByTruncatingTail;
    }
    _selector.documentView = filas;
    [filas scrollPoint:NSMakePoint(0, NSHeight(filas.frame))];
    [_barra.contentView addSubview:_selector];
    [self actualizar];
}
- (void)pedirFuentes:(void (^)(SCShareableContent *, NSError *))listo {
    [SCShareableContent getShareableContentExcludingDesktopWindows:YES onScreenWindowsOnly:YES completionHandler:listo];
}
- (void)buscarFuentes:(BOOL)directa {
    _eligiendo = YES;
    _directa = directa;
    _aviso.stringValue = @"";
    [self actualizar];
    NSUInteger seleccion = ++_seleccion;
    __weak T4Voz *debil = self;
    [self pedirFuentes:^(SCShareableContent *contenido, NSError *error) {
        dispatch_async(dispatch_get_main_queue(), ^{
            T4Voz *voz = debil;
            if (!voz || seleccion != voz->_seleccion || voz->_cerrada) return;
            if (error || !contenido) {
                [voz soltarPantalla:YES];
                [voz error:@"Allow T4 in Privacy & Security → Screen & System Audio Recording to draw or capture."];
            } else [voz ofrecer:[voz fuentes:contenido]];
        });
    }];
}
- (void)compartir:(id)sender {
    (void)sender;
    if (_terminando || _pausa) return;
    if (_eligiendo || _fuente) { [self guardarTinta]; [self soltarPantalla:YES]; return; }
    [self buscarFuentes:NO];
}
- (void)ubicarLienzo:(CGRect)r {
    NSRect marco = NSMakeRect(r.origin.x, NSMaxY(NSScreen.screens.firstObject.frame)-CGRectGetMaxY(r), r.size.width, r.size.height);
    [_panelTinta setFrame:marco display:YES];
    if (!_panelTinta.isVisible) [_panelTinta orderFrontRegardless];
    // Recibe los atajos sin activar T4. Al ocultarlo, el teclado vuelve a la otra ventana.
    [_panelTinta makeKeyWindow];
    [_panelTinta makeFirstResponder:_lienzo];
}
- (void)ritmoFotos {
    [_intervalo invalidate];
    __weak T4Voz *debil = self;
    _intervalo = [NSTimer timerWithTimeInterval:_video && !_guardandoVideo ? 0.1 : 0.35 repeats:YES block:^(NSTimer *timer) {
        (void)timer;
        [debil capturar];
    }];
    [NSRunLoop.mainRunLoop addTimer:_intervalo forMode:NSRunLoopCommonModes];
}

- (void)detenerVideo {
    _grabarAlCompartir = NO;
    T4Video *video = _video;
    if (!video || _guardandoVideo) return;
    _guardandoVideo = YES;
    int64_t duracion = MAX(100, self.ms - video.inicio);
    if (_intervalo) [self ritmoFotos];
    [self actualizar];
    dispatch_async(_imagenes, ^{
        [video terminar:duracion completo:^(BOOL ok) {
            dispatch_async(dispatch_get_main_queue(), ^{
                if (self->_cerrada || self->_video != video) {
                    unlink(video.ruta.fileSystemRepresentation);
                    return;
                }
                self->_video = nil;
                self->_guardandoVideo = NO;
                if (ok) [self emitir:@{@"tipo":@"video", @"ruta":video.ruta, @"duracionMs":@(duracion), @"mime":@"video/mp4"}];
                else [self error:@"Could not save the video. Check available disk space."];
                [self actualizar];
                [self finalizar];
            });
        }];
    });
}

- (void)cuadroVideo:(int64_t)ms {
    T4Video *video = _video;
    id cuadro = _cuadro;
    if (!video || _guardandoVideo || !cuadro) return;
    dispatch_async(_imagenes, ^{
        if (![video agregar:(__bridge CGImageRef)cuadro ms:ms])
            dispatch_async(dispatch_get_main_queue(), ^{
                if (self->_video == video) [self detenerVideo];
            });
    });
}

- (void)grabar:(id)sender {
    (void)sender;
    if (_cerrada || _pausa || _terminando || _guardandoVideo || _eligiendo) return;
    if (_video) { [self detenerVideo]; return; }
    if (!_fuente) {
        _grabarAlCompartir = YES;
        [self compartir:nil];
        return;
    }
    if (!_comparte || _bloqueo || !_cuadro) return;
    _grabarAlCompartir = NO;
    _video = [T4Video new];
    _video.inicio = self.ms;
    NSString *nombre = [NSString stringWithFormat:@"clip-%lu.mp4", (unsigned long)++_numeroVideo];
    _video.ruta = [_carpeta.ruta stringByAppendingPathComponent:nombre];
    [self cuadroVideo:0];
    [self ritmoFotos];
    [self actualizar];
}
- (void)empezarFotos {
    _eligiendo = NO;
    _directa = NO;
    _lienzo.herramienta = T4Puntero;
    [_panelTinta orderOut:nil];
    _panelTinta.ignoresMouseEvents = YES;
    [self ritmoFotos];
    [self actualizar];
    [self capturar];
}
- (void)elegir:(NSButton *)b {
    if (_eligiendo && (NSUInteger)b.tag < _opciones.count) [self usar:_opciones[b.tag]];
}
- (void)usar:(T4Fuente *)fuente {
    _fuente = fuente;
    _aviso.stringValue = @"";
    _opciones = nil;
    [_selector removeFromSuperview];
    _selector = nil;
    _panelTinta = panel(NO, NSMakeRect(0,0,1,1));
    _lienzo = [[T4Lienzo alloc] initWithFrame:_panelTinta.contentView.bounds];
    _lienzo.trazos = [NSMutableArray array];
    _lienzo.color = _color;
    _panelTinta.contentView = _lienzo;
    __weak T4Voz *debil = self;
    _lienzo.cambio = ^{ [debil cambioTinta]; };
    _lienzo.tecla = ^BOOL(NSString *tecla, BOOL comando) { return [debil tecla:tecla comando:comando]; };
    _lienzo.recortar = ^(CGRect r) {
        T4Voz *voz = debil;
        if (!voz || !voz->_eligiendo) return;
        CGRect monitor = voz->_fuente.monitor;
        // Redondear hacia adentro para no sumar una fila o una columna ajena.
        CGFloat x = ceil(r.origin.x), y = ceil(r.origin.y);
        voz->_fuente.zona = CGRectMake(monitor.origin.x + x, monitor.origin.y + y,
            floor(CGRectGetMaxX(r))-x, floor(CGRectGetMaxY(r))-y);
        [voz empezarFotos];
    };
    if (_fuente.pantalla && CGRectIsEmpty(_fuente.zona)) {
        _lienzo.herramienta = T4Recorte;
        [self ubicarLienzo:_fuente.monitor];
        [self actualizar];
    } else [self empezarFotos];
}

- (void)devolver:(T4Instante *)foto ruta:(NSString *)ruta pedido:(NSString *)pedido {
    NSMutableDictionary *d = [@{@"tipo":@"foto", @"pedido":pedido, @"tomada":@(foto.ms)} mutableCopy];
    if (ruta) d[@"ruta"] = ruta;
    [self emitir:d];
}
- (void)guardar:(T4Instante *)foto pedido:(NSString *)pedido tinta:(NSArray *)trazos {
    if (!foto || _guardando >= 8) {
        if (pedido.length) [self devolver:nil ruta:nil pedido:pedido];
        else [self error:@"No recent image. Check the captured window and try again."];
        return;
    }
    _guardando++;
    foto.usada = YES;
    T4Carpeta *carpeta = _carpeta;
    NSUInteger seleccion = _seleccion;
    dispatch_async(_imagenes, ^{
        NSData *datos = [foto pngConTrazos:trazos marcar:pedido.length];
        NSString *ruta = [carpeta guardar:datos extension:@"png"];
        dispatch_async(dispatch_get_main_queue(), ^{
            self->_guardando--;
            if (self->_cerrada) {
                if (ruta) dispatch_async(self->_imagenes, ^{ unlink(ruta.fileSystemRepresentation); });
            } else if (ruta && !pedido.length && seleccion != self->_seleccion && !self->_terminando) {
                // El guardado terminó después de cambiar de ventana. No asociarlo a la nueva.
                [self emitir:@{@"tipo":@"foto", @"ruta":ruta, @"tomada":@(foto.ms), @"otraFuente":@YES}];
            } else if (ruta) {
                [self devolver:foto ruta:ruta pedido:pedido];
            } else {
                foto.usada = NO;
                if (pedido.length) [self devolver:nil ruta:nil pedido:pedido];
                [self error:@"Could not save the screenshot."];
            }
            [self finalizar];
        });
    });
}

- (void)ocultarTinta {
    [_revelar invalidate];
    _revelar = nil;
    _dibujo = nil;
    _lienzo.actual = nil;
    [_lienzo.trazos removeAllObjects];
    _lienzo.herramienta = T4Puntero;
    [_panelTinta orderOut:nil];
}
- (void)soltarPantalla:(BOOL)olvidar {
    [self detenerVideo];
    _cuadro = nil;
    _seleccion++;
    _turno++;
    _ocupada = NO;
    [_intervalo invalidate];
    _intervalo = nil;
    _eligiendo = _directa = _fotoAlCompartir = NO;
    _dibujarAlCompartir = T4Puntero;
    if (_selector || _bloqueo) _aviso.stringValue = @"";
    [_selector removeFromSuperview];
    _selector = nil;
    _opciones = nil;
    [self ocultarTinta];
    [_panelTinta orderOut:nil];
    _panelTinta = nil;
    _lienzo = nil;
    _fuente.cancelada = YES;
    _fuente = nil;
    _bloqueo = nil;
    if (olvidar) _historial = [T4Historial new];
    else _historial.fotos.lastObject.hasta = MIN(self.ms, _historial.fotos.lastObject.hasta);
    if (_comparte) [self emitir:@{@"tipo":@"pantalla", @"si":@NO, @"alTerminar":@(_terminando && !olvidar)}];
    _comparte = NO;
    [self actualizar];
}

// Una sola solicitud a ScreenCaptureKit en vuelo. El semáforo espera en la cola de
// imágenes y tiene plazo aun si el sistema no devuelve la llamada.
- (NSString *)leer:(T4Fuente *)fuente en:(T4Instante *)foto {
    CGRect marco = fuente.marco;
    SCStreamConfiguration *c = ajustes(fuente, marco);
    if (!c || fuente.cancelada) return @"Capture paused. Check the selection or close private windows.";
    dispatch_semaphore_t lista = dispatch_semaphore_create(0);
    __block id objeto = nil;
    foto.ms = self.ms;
    CGEventRef cursor = CGEventCreate(NULL);
    foto.puntero = cursor ? CGEventGetLocation(cursor) : CGPointMake(-CGFLOAT_MAX,-CGFLOAT_MAX);
    if (cursor) CFRelease(cursor);
    [SCScreenshotManager captureImageWithFilter:fuente.filtro configuration:c
        completionHandler:^(CGImageRef imagen, NSError *fallo) {
            if (imagen && !fallo) objeto = CFBridgingRelease(CGImageRetain(imagen));
            dispatch_semaphore_signal(lista);
        }];
    if (dispatch_semaphore_wait(lista, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC)) || !objeto)
        return @"Screen capture failed. Check recording access and the captured window.";
    CGImageRef imagen = (__bridge CGImageRef)objeto;
    if (CGImageGetWidth(imagen) != c.width || CGImageGetHeight(imagen) != c.height ||
        !CGRectEqualToRect(marco, fuente.marco)) return @"Selection changed. Waiting for a stable image.";
    if (fuente.cancelada) return @"Capture paused.";
    foto.marco = marco;
    foto.ventana = fuente.ventana;
    foto.cuadro = objeto;
    foto.jpeg = codificar(imagen, NO);
    return foto.jpeg ? nil : @"Could not prepare the screenshot.";
}

- (void)capturar {
    if (_ocupada || _cerrada || _terminando || _pausa || !_fuente || _eligiendo) return;
    _ocupada = YES;
    T4Fuente *fuente = _fuente;
    NSUInteger turno = _turno;
    T4Instante *foto = [T4Instante new];
    foto.tinta = _lienzo.trazos;
    dispatch_async(_imagenes, ^{
        NSString *error = [self leer:fuente en:foto];
        dispatch_async(dispatch_get_main_queue(), ^{
            if (turno != self->_turno || fuente != self->_fuente) return;
            self->_ocupada = NO;
            if (error) { [self bloquear:error]; return; }
            [self recibirFoto:foto];
        });
    });
}
- (void)bloquear:(NSString *)error {
    if ([_bloqueo isEqual:error]) return;
    [self detenerVideo];
    _cuadro = nil;
    _bloqueo = error;
    [self guardarTinta];
    [self ocultarTinta];
    _historial.fotos.lastObject.hasta = MIN(self.ms, _historial.fotos.lastObject.hasta);
    if (_comparte) [self emitir:@{@"tipo":@"pantalla", @"si":@NO}];
    _comparte = NO;
    [self error:error];
}
- (void)recibirFoto:(T4Instante *)foto {
    if (_bloqueo) _aviso.stringValue = @"";
    _bloqueo = nil;
    if (!_comparte) {
        _comparte = YES;
        [self emitir:@{@"tipo":@"pantalla", @"si":@YES}];
        [self actualizar];
    }
    T4Instante *anterior = _historial.fotos.lastObject;
    if (_lienzo.herramienta && !CGRectEqualToRect(anterior.marco, foto.marco)) {
        [self guardarTinta];
        [self ocultarTinta];
        foto.tinta = nil;
        [self actualizar];
    }
    _cuadro = foto.cuadro;
    foto.cuadro = nil;
    if (_grabarAlCompartir) [self grabar:nil];
    else if (_video) [self cuadroVideo:foto.ms - _video.inicio];
    [_historial agregar:foto];
    if (_fotoAlCompartir) { _fotoAlCompartir = NO; [self fotografiar:nil]; }
    if (_dibujarAlCompartir) {
        T4Herramienta tipo = _dibujarAlCompartir;
        _dibujarAlCompartir = T4Puntero;
        [self usarHerramienta:tipo];
    }
}

- (void)pedirFoto:(NSString *)pedido ms:(int64_t)ms {
    if ([_pedidos containsObject:pedido]) { [self devolver:nil ruta:nil pedido:pedido]; return; }
    [_pedidos addObject:pedido];
    if (_pedidos.count > 256) [_pedidos removeObjectAtIndex:0];
    T4Instante *foto = ms <= self.ms ? [_historial en:ms] : nil;
    if (foto.usada) foto = nil;
    if (foto) for (T4Instante *otra in _historial.fotos.reverseObjectEnumerator) {
        if (!otra.usada || llabs(otra.ms - foto.ms) > 2500 || !CGRectEqualToRect(otra.marco, foto.marco)) continue;
        if (hypot(otra.puntero.x-foto.puntero.x, otra.puntero.y-foto.puntero.y) < 8 &&
            [otra.jpeg isEqual:foto.jpeg] && (otra.tinta == foto.tinta || [otra.tinta isEqual:foto.tinta])) {
            foto = nil; break;
        }
    }
    [self guardar:foto pedido:pedido tinta:foto.tinta];
}

- (void)usarHerramienta:(T4Herramienta)tipo {
    if (_pausa || _terminando || _eligiendo) return;
    if (!_fuente) {
        [self buscarFuentes:YES];
        _dibujarAlCompartir = tipo;
        return;
    }
    T4Instante *foto = _historial.fotos.lastObject;
    if (!_comparte || !foto) return;
    if (_lienzo.herramienta == tipo) {
        [self guardarTinta];
        [self ocultarTinta];
    } else {
        _lienzo.herramienta = tipo;
        _panelTinta.ignoresMouseEvents = NO;
        [self ubicarLienzo:foto.marco];
        _lienzo.needsDisplay = YES;
    }
    [self actualizar];
}
- (void)dibujar:(NSButton *)sender { [self usarHerramienta:(T4Herramienta)sender.tag]; }
- (void)pintarCon:(NSInteger)color {
    _color = _lienzo.color = color;
    [self actualizar];
}
- (void)colorear:(NSButton *)sender { [self pintarCon:sender.tag]; }
- (BOOL)tecla:(NSString *)tecla comando:(BOOL)comando {
    if (!tecla.length || _lienzo.actual) return NO;
    unichar c = [tecla characterAtIndex:0];
    if (comando) {
        if (c != 'z') return NO;
        [self deshacer:nil];
        return YES;
    }
    if (c == 27) {
        if (_eligiendo) [self soltarPantalla:YES];
        else if (_lienzo.herramienta) [self usarHerramienta:_lienzo.herramienta];
        return YES;
    }
    if (_eligiendo) return NO;
    if (c >= '1' && c < '1' + COLORES) { [self pintarCon:c - '1']; return YES; }
    if (c == NSDeleteCharacter || c == NSBackspaceCharacter || c == NSDeleteFunctionKey) { [self borrar:nil]; return YES; }
    T4Herramienta tipo = c == 'p' ? T4Lapiz : c == 'r' ? T4Caja : c == 'a' ? T4Flecha : T4Puntero;
    if (!tipo) return NO;
    if (tipo != _lienzo.herramienta) [self usarHerramienta:tipo];
    return YES;
}
- (void)esperarTinta {
    __weak T4Voz *debil = self;
    _revelar = [NSTimer scheduledTimerWithTimeInterval:1.35 repeats:NO block:^(NSTimer *timer) {
        (void)timer;
        T4Voz *v = debil;
        // Con el puntero sobre la barra la persona va a deshacer o a cambiar de herramienta.
        if (v && NSPointInRect(NSEvent.mouseLocation, v->_barra.frame)) [v esperarTinta];
        else [v guardarTinta];
    }];
}
- (void)cambioTinta {
    [_revelar invalidate];
    _revelar = nil;
    if (_lienzo.trazos.count && !_lienzo.actual) {
        _dibujo = [_historial en:self.ms] ?: _dibujo ?: _historial.fotos.lastObject;
        [self esperarTinta];
    }
    [self actualizar];
}
- (void)deshacer:(id)sender {
    (void)sender;
    [_lienzo.trazos removeLastObject];
    _lienzo.needsDisplay = YES;
    [self cambioTinta];
}
- (void)borrar:(id)sender {
    (void)sender;
    [_lienzo.trazos removeAllObjects];
    _lienzo.needsDisplay = YES;
    [self cambioTinta];
}
- (void)guardarTinta {
    if (!_lienzo.trazos.count) return;
    [_revelar invalidate];
    _revelar = nil;
    [self guardar:_dibujo ?: _historial.fotos.lastObject pedido:@"" tinta:[_lienzo.trazos copy]];
    _dibujo = nil;
    [_lienzo.trazos removeAllObjects];
    _lienzo.needsDisplay = YES;
    [self actualizar];
}
- (void)fotografiar:(id)sender {
    (void)sender;
    if (_pausa || _terminando || _eligiendo) return;
    if (!_fuente) {
        [self buscarFuentes:YES];
        _fotoAlCompartir = YES;
    } else if (_lienzo.trazos.count) [self guardarTinta];
    else if (_comparte) [self guardar:[_historial en:self.ms] pedido:@"" tinta:nil];
}

- (BOOL)enviarTexto {
    NSString *texto = [_entrada.stringValue stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    if (!texto.length) return YES;
    if (![self emitir:@{@"tipo":@"nota", @"texto":texto}]) {
        [self error:@"Please split this note into shorter parts."];
        return NO;
    }
    _entrada.stringValue = @"";
    return YES;
}
- (void)anotar:(id)sender { (void)sender; if (!_terminando) [self enviarTexto]; }

- (void)pausa:(BOOL)si {
    if (_pausa == si || _terminando) return;
    _pausa = si;
    if (si) {
        [self detenerVideo];
        _cuadro = nil;
        [self guardarTinta];
        if (_eligiendo) [self soltarPantalla:YES];
        [self ocultarTinta];
        [self ocultarMarca];
        _turno++;
        _ocupada = NO;
        _fuente.cancelada = YES;
        if (_comparte) [self emitir:@{@"tipo":@"pantalla", @"si":@NO}];
        _comparte = NO;
        _historial.fotos.lastObject.hasta = MIN(self.ms, _historial.fotos.lastObject.hasta);
        [_micro detener:YES alTerminar:nil];
        _estadoMicro.stringValue = @"Paused";
        _estadoMicro.textColor = NSColor.systemOrangeColor;
    } else {
        _fuente.cancelada = NO;
        [self iniciarMicro];
        [self capturar];
    }
    [self emitir:@{@"tipo":@"pausa", @"si":@(si)}];
    [self actualizar];
}
- (void)pausar:(id)sender { (void)sender; [self pausa:!_pausa]; }
- (void)cancelar:(id)sender {
    if (_cerrada) return;
    if ([sender isKindOfClass:NSNotification.class]) _barra = nil;
    olvidarNovedades();
    [self emitir:@{@"tipo":@"cancelar"}];
    [self cerrar];
}
- (void)finalizar {
    if (!_terminando || !_finMicro || _guardando || _video || _fin || _cerrada) return;
    _fin = YES;
    [self emitir:@{@"tipo":@"fin"}];
}
- (void)terminar:(id)sender {
    (void)sender;
    if (_terminando || ![self enviarTexto]) return;
    _terminando = YES;
    [_medir invalidate];
    [self ocultarMarca];
    [self guardarTinta];
    [self soltarPantalla:NO];
    [_barra orderOut:nil];
    [_micro detener:YES alTerminar:^{
        self->_finMicro = YES;
        [self finalizar];
    }];
}
- (void)cambiaronPantallas:(NSNotification *)n {
    (void)n;
    if (_cerrada || _terminando || !_barra) return;
    // Un monitor o recorte que perdió su geometría ya no es la fuente elegida.
    if (_fuente.pantalla && (!CGDisplayIsActive(_fuente.pantalla) ||
        !CGRectEqualToRect(CGDisplayBounds(_fuente.pantalla), _fuente.monitor))) {
        [self soltarPantalla:YES];
        [self error:@"The display changed. Choose a screen or window to capture again."];
    }
    NSRect zona = (_barra.screen ?: NSScreen.mainScreen).visibleFrame;
    NSRect r = t4_en_pantalla(_barra.frame, zona, _barra.frame.size);
    if (!NSEqualRects(r, _barra.frame)) [_barra setFrame:r display:YES];
}
- (void)cerrar {
    if (_cerrada) return;
    _cerrada = YES;
    [NSNotificationCenter.defaultCenter removeObserver:self];
    T4Video *video = _video;
    _video = nil;
    if (video) dispatch_async(_imagenes, ^{ [video cancelar]; });
    [_medir invalidate];
    [self ocultarMarca];
    _panelMarca = nil;
    _lienzoMarca = nil;
    [self soltarPantalla:YES];
    [_barra orderOut:nil];
    _barra = nil;
    [_micro detener:NO alTerminar:nil];
    _micro = nil;
    _carpeta = nil;
}

- (void)orden:(NSDictionary *)d {
    NSString *tipo = cadena(d[@"tipo"]);
    if ([tipo isEqual:@"estado"]) {
        if ([d[@"oscuro"] isKindOfClass:NSNumber.class] && _oscuro != [d[@"oscuro"] boolValue]) {
            _oscuro = !_oscuro;
            [self aplicarTema];
        }
        if (d[@"micro"] && !_pausa && !_sinMicro && !_falloMicro) {
            NSString *micro = cadena(d[@"micro"]);
            if (micro.length && (_listoMicro || ![micro isEqual:@"Listening"])) _estadoMicro.stringValue = micro;
        }
        if (d[@"agente"]) _agente.stringValue = cadena(d[@"agente"]);
        _estadoMicro.toolTip = _estadoMicro.stringValue;
        _agente.toolTip = _agente.stringValue;
        if (d[@"respuesta"]) mostrarTexto(_respuesta, cadena(d[@"respuesta"]), YES);
        if ([d[@"notas"] isKindOfClass:NSNumber.class]) {
            NSInteger n = [d[@"notas"] integerValue];
            NSInteger fotos = [d[@"fotos"] isKindOfClass:NSNumber.class] ? [d[@"fotos"] integerValue] : 0;
            NSString *cuenta = [NSString stringWithFormat:@"%ld %@", (long)n, n == 1 ? @"note" : @"notes"];
            _notas.stringValue = fotos ? [cuenta stringByAppendingFormat:@" · %ld img", (long)fotos] : cuenta;
            _notas.toolTip = _notas.stringValue;
            _notas.hidden = !n && !fotos;
        }
        [self actualizar];
    } else if ([tipo isEqual:@"foto"]) {
        NSString *pedido = cadena(d[@"pedido"]);
        if (!pedido.length || pedido.length > 512 || ![d[@"ms"] isKindOfClass:NSNumber.class]) {
            [self error:@"Invalid screenshot request."];
            return;
        }
        [self pedirFoto:pedido ms:[d[@"ms"] longLongValue]];
    } else if ([tipo isEqual:@"pausa"] && [d[@"si"] isKindOfClass:NSNumber.class]) {
        [self pausa:[d[@"si"] boolValue]];
    } else if ([tipo isEqual:@"terminar"]) {
        [self terminar:nil];
    } else [self error:@"Unknown voice command."];
}
@end

// Solo se usa en main.
static id actual;

API_AVAILABLE(macos(14.2))
static void ejecutar(NSDictionary *d) {
    T4Voz *voz = actual;
    NSString *tipo = cadena(d[@"tipo"]), *sesion = cadena(d[@"sesion"]);
    if ([tipo isEqual:@"cerrar"]) {
        [voz cerrar];
        actual = nil;
        return;
    }
    if (![tipo isEqual:@"abrir"]) { [voz orden:d]; return; }
    if (voz) {
        encolar(sesion, 0, @{@"tipo":@"fatal", @"texto":@"A voice session is already open."});
        return;
    }
    olvidarNovedades();
    if (!sesion.length || sesion.length > 128 ||
        [sesion rangeOfString:@"[^A-Za-z0-9-]" options:NSRegularExpressionSearch].location != NSNotFound) {
        encolar(@"", 0, @{@"tipo":@"fatal", @"texto":@"Invalid voice session."});
        return;
    }
    voz = [[T4Voz alloc] initConOrden:d];
    if (!voz) {
        encolar(sesion, 0, @{@"tipo":@"fatal", @"texto":@"Cannot open the private voice folder."});
        return;
    }
    actual = voz;
    [voz abrir];
}

int32_t t4_mac_voz_disponible(void) {
    if (@available(macOS 14.2, *)) return 1;
    return 0;
}

int32_t t4_mac_voz_orden(const uint8_t *json, uint64_t n) {
    @autoreleasepool {
        if (!json || !n || n > 1024 * 1024) return 0;
        NSData *datos = [NSData dataWithBytes:json length:n];
        NSDictionary *d = [NSJSONSerialization JSONObjectWithData:datos options:0 error:NULL];
        if (![d isKindOfClass:NSDictionary.class] || !cadena(d[@"tipo"]).length) return 0;
        if (@available(macOS 14.2, *)) {
            // Nunca esperar a main desde Go: al cerrar T4, main puede estar esperando a Go.
            if (NSThread.isMainThread) ejecutar(d);
            else dispatch_async(dispatch_get_main_queue(), ^{ ejecutar(d); });
            return 1;
        }
        return 0;
    }
}

uint64_t t4_mac_voz_evento(uint8_t *out, uint64_t cap) {
    @autoreleasepool {
        NSData *datos = nil;
        os_unfair_lock_lock(&candado);
        if (novedades.count && out && novedades.firstObject.length <= cap) {
            datos = novedades.firstObject;
            [novedades removeObjectAtIndex:0];
        }
        os_unfair_lock_unlock(&candado);
        [datos getBytes:out length:datos.length];
        return datos.length;
    }
}
