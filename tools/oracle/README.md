# Oráculo de la barra lateral

Corre las funciones reales del cliente oficial de T3 Code y guarda qué muestran, para comparar con `t3_state::shell`.

- `official.ts`: el cliente oficial, sin red ni pantalla y con un reloj que se mueve a mano. Lo poco vuelto a escribir está marcado con `COPIA`.
- `random.ts`: inventa servidores, hilos y cambios con una semilla fija, y los escribe con los codificadores oficiales.
- `main.ts`: arma los archivos de `fixtures/shell/`.
- `many.sh`: prueba muchas semillas sin guardarlas (20.000 casos en 20 segundos).

```sh
node tools/oracle/main.ts <copia de t3code> random fixtures/shell/random.jsonl.gz 1 300
node tools/oracle/main.ts <copia de t3code> recorded <cinta.json> fixtures/shell/<nombre>.jsonl.gz
tools/oracle/many.sh 100000 4000
```

`cargo test -p t3-state --test shell` repite los casos guardados sin Node y sin red. La copia de T3 Code con dependencias es la de [`tools/contracts`](../contracts/README.md). Las cintas grabadas las hace `t4-list live`.
