#!/usr/bin/env bash
# Sube N archivos STL en paralelo a POST /api/v1/print-requests y mide cada pedido.
# Uso: ./carga_concurrente.sh [N=20] [URL=http://localhost:8080]
set -u
N=${1:-20}
URL=${2:-http://localhost:8080}
DIR=$(mktemp -d)
trap 'rm -rf "$DIR"' EXIT

# STL ASCII mínimo y válido: un tetraedro de 10 mm
cat > "$DIR/pieza.stl" <<'EOF'
solid tetra
facet normal 0 0 -1
 outer loop
  vertex 0 0 0
  vertex 10 0 0
  vertex 0 10 0
 endloop
endfacet
facet normal 0 -1 0
 outer loop
  vertex 0 0 0
  vertex 0 0 10
  vertex 10 0 0
 endloop
endfacet
facet normal -1 0 0
 outer loop
  vertex 0 0 0
  vertex 0 10 0
  vertex 0 0 10
 endloop
endfacet
facet normal 0.577 0.577 0.577
 outer loop
  vertex 10 0 0
  vertex 0 0 10
  vertex 0 10 0
 endloop
endfacet
endsolid tetra
EOF

echo "Lanzando $N subidas concurrentes a $URL ..."
inicio=$(date +%s.%N)
for i in $(seq 1 "$N"); do
  curl -s -o "$DIR/resp_$i.txt" \
    -w "cliente $i -> HTTP %{http_code} en %{time_total}s\n" \
    -X POST "$URL/api/v1/print-requests" \
    -F "name=Cliente $i" \
    -F "email=cliente$i@fi.uba.ar" \
    -F "description=Prueba de concurrencia $i" \
    -F "stl=@$DIR/pieza.stl" &
done
wait
fin=$(date +%s.%N)

echo
echo "Tiempo total: $(echo "$fin - $inicio" | bc)s"
echo "Respuestas distintas de 2xx:"
grep -L '"id"' "$DIR"/resp_*.txt | while read -r f; do echo "  $f: $(cat "$f")"; done
