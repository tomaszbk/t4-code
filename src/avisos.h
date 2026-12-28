// El adaptador no recibe títulos, texto del chat ni ids de servidores o hilos.
#pragma once
#include <stdint.h>

// Entrada de t4_mac_escritorio y bits de su respuesta (avisos_escritorio.blood).
enum { T4_FIN = -1, T4_BANDEJA = 1, T4_AVISOS = 2, T4_PEDIR = 4, T4_SONIDO = 8 };
enum { T4_ICONO = 1, T4_ABRIR = 2, T4_SALIR = 4, T4_SIN_AVISOS = 8, T4_DENEGADO = 16, T4_TOQUE = 32 };

int32_t t4_mac_escritorio(int32_t modo);
void t4_mac_aviso(const uint8_t *clave, uint64_t n, const uint8_t *titulo, uint64_t ancho, const uint8_t *texto, uint64_t largo, int32_t sonido);
uint64_t t4_mac_toque_aviso(uint8_t *sale, uint64_t espacio);
