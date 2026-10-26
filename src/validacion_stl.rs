use std::io::Cursor;
use stl_io::IndexedMesh;
const TAMANIO_MAX_NOMBRE: usize = 255;
const EXTENSION_STL: &str = ".stl";
const BYTES_ENCABEZADO_BINARIO: usize = 80;
const BYTES_CANTIDAD_TRIANGULOS: usize = 4;
const BYTES_POR_TRIANGULO_BINARIO: u64 = 50;

#[derive(Debug, Clone, PartialEq)]
pub struct MetadatosStl {
    pub nombre: String,
    pub tamanio_bytes: usize,
    pub ancho: f64,
    pub profundidad: f64,
    pub alto: f64,
}

#[derive(Debug, PartialEq)]
pub enum ErrorStl {
    NombreInvalido,
    ExtensionIncorrecta,
    ArchivoVacio,
    ArchivoMuyGrande,
    StlInvalido,
    SinTriangulos,
    CoordenadasInvalidas,
    SinVolumen,
}

impl std::fmt::Display for ErrorStl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ErrorStl::NombreInvalido => write!(f, "El nombre del archivo no es válido"),
            ErrorStl::ExtensionIncorrecta => write!(f, "El archivo debe tener extensión .stl"),
            ErrorStl::ArchivoVacio => write!(f, "El archivo está vacío"),
            ErrorStl::ArchivoMuyGrande => {
                write!(f, "El archivo supera el tamaño máximo permitido")
            }
            ErrorStl::StlInvalido => write!(f, "No se pudo leer el archivo STL"),
            ErrorStl::SinTriangulos => write!(f, "El archivo no contiene triángulos"),
            ErrorStl::CoordenadasInvalidas => {
                write!(f, "El modelo tiene coordenadas inválidas")
            }
            ErrorStl::SinVolumen => write!(f, "El modelo tiene alguna dimensión nula"),
        }
    }
}

impl std::error::Error for ErrorStl {}

impl ErrorStl {
    /// Código HTTP que corresponde a cada error.
    #[allow(dead_code)]
    pub fn codigo_http(&self) -> u16 {
        match self {
            ErrorStl::NombreInvalido | ErrorStl::ExtensionIncorrecta | ErrorStl::ArchivoVacio => {
                400
            }

            ErrorStl::ArchivoMuyGrande => 413,

            ErrorStl::StlInvalido
            | ErrorStl::SinTriangulos
            | ErrorStl::CoordenadasInvalidas
            | ErrorStl::SinVolumen => 422,
        }
    }
}

pub fn validar_stl(
    nombre_archivo: &str,
    bytes: &[u8],
    tamanio_maximo: usize,
) -> Result<MetadatosStl, ErrorStl> {
    if bytes.is_empty() {
        return Err(ErrorStl::ArchivoVacio);
    }

    if bytes.len() > tamanio_maximo {
        return Err(ErrorStl::ArchivoMuyGrande);
    }

    let nombre = limpiar_nombre(nombre_archivo)?;

    // Un archivo llamado solo ".stl" no tiene nombre real.
    if nombre.to_lowercase() == EXTENSION_STL {
        return Err(ErrorStl::NombreInvalido);
    }

    if !nombre.to_lowercase().ends_with(EXTENSION_STL) {
        return Err(ErrorStl::ExtensionIncorrecta);
    }

    let malla = leer_stl(bytes)?;

    if malla.faces.is_empty() {
        return Err(ErrorStl::SinTriangulos);
    }

    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];

    for cara in &malla.faces {
        for indice in cara.vertices {
            let vertice = malla.vertices[indice];

            for eje in 0..3 {
                let coordenada = vertice.0[eje];

                if !coordenada.is_finite() {
                    return Err(ErrorStl::CoordenadasInvalidas);
                }

                if coordenada < min[eje] {
                    min[eje] = coordenada;
                }

                if coordenada > max[eje] {
                    max[eje] = coordenada;
                }
            }
        }
    }

    let ancho = max[0] - min[0];
    let profundidad = max[1] - min[1];
    let alto = max[2] - min[2];

    if !ancho.is_finite() || !profundidad.is_finite() || !alto.is_finite() {
        return Err(ErrorStl::CoordenadasInvalidas);
    }

    let ancho = redondear_a_centesimas(ancho);
    let profundidad = redondear_a_centesimas(profundidad);
    let alto = redondear_a_centesimas(alto);

    if ancho <= 0.0 || profundidad <= 0.0 || alto <= 0.0 {
        return Err(ErrorStl::SinVolumen);
    }

    Ok(MetadatosStl {
        nombre,
        tamanio_bytes: bytes.len(),
        ancho,
        profundidad,
        alto,
    })
}

fn redondear_a_centesimas(valor: f32) -> f64 {
    (f64::from(valor) * 100.0).round() / 100.0
}

fn limpiar_nombre(nombre: &str) -> Result<String, ErrorStl> {
    let nombre = nombre.rsplit(['/', '\\']).next().unwrap_or("").trim();

    if nombre.is_empty()
        || nombre.chars().count() > TAMANIO_MAX_NOMBRE
        || nombre.chars().any(|c| c.is_control())
    {
        return Err(ErrorStl::NombreInvalido);
    }

    Ok(nombre.to_string())
}

fn leer_stl(bytes: &[u8]) -> Result<IndexedMesh, ErrorStl> {
    if tiene_formato_binario(bytes) && bytes.starts_with(b"solid") {
        let mut corregido = bytes.to_vec();
        corregido[0] = b' ';
        return stl_io::read_stl(&mut Cursor::new(corregido)).map_err(|_| ErrorStl::StlInvalido);
    }

    stl_io::read_stl(&mut Cursor::new(bytes)).map_err(|_| ErrorStl::StlInvalido)
}

fn tiene_formato_binario(bytes: &[u8]) -> bool {
    let inicio_de_triangulos = BYTES_ENCABEZADO_BINARIO + BYTES_CANTIDAD_TRIANGULOS;

    if bytes.len() < inicio_de_triangulos {
        return false;
    }

    let cantidad = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]);

    let tamanio_esperado =
        inicio_de_triangulos as u64 + u64::from(cantidad) * BYTES_POR_TRIANGULO_BINARIO;

    bytes.len() as u64 >= tamanio_esperado
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITE: usize = 1_000_000;

    type Triangulo = [[f32; 3]; 3];

    /// Los 12 triángulos de una caja con una esquina en el origen.
    fn triangulos_de_caja(ancho: f32, profundidad: f32, alto: f32) -> Vec<Triangulo> {
        let v = [
            [0.0, 0.0, 0.0],
            [ancho, 0.0, 0.0],
            [ancho, profundidad, 0.0],
            [0.0, profundidad, 0.0],
            [0.0, 0.0, alto],
            [ancho, 0.0, alto],
            [ancho, profundidad, alto],
            [0.0, profundidad, alto],
        ];
        let caras = [
            (0, 2, 1),
            (0, 3, 2),
            (4, 5, 6),
            (4, 6, 7),
            (0, 1, 5),
            (0, 5, 4),
            (1, 2, 6),
            (1, 6, 5),
            (2, 3, 7),
            (2, 7, 6),
            (3, 0, 4),
            (3, 4, 7),
        ];
        caras.iter().map(|&(a, b, c)| [v[a], v[b], v[c]]).collect()
    }

    fn stl_ascii(triangulos: &[Triangulo]) -> Vec<u8> {
        let mut texto = String::from("solid prueba\n");
        for triangulo in triangulos {
            texto.push_str("facet normal 0 0 0\n outer loop\n");
            for v in triangulo {
                texto.push_str(&format!("  vertex {} {} {}\n", v[0], v[1], v[2]));
            }
            texto.push_str(" endloop\nendfacet\n");
        }
        texto.push_str("endsolid prueba\n");
        texto.into_bytes()
    }

    /// STL binario: 80 bytes de encabezado, 4 de cantidad y 50 por triángulo.
    fn stl_binario(encabezado: &str, triangulos: &[Triangulo]) -> Vec<u8> {
        let mut bytes = vec![0u8; BYTES_ENCABEZADO_BINARIO];
        bytes[..encabezado.len()].copy_from_slice(encabezado.as_bytes());
        bytes.extend_from_slice(&(triangulos.len() as u32).to_le_bytes());
        for triangulo in triangulos {
            for _ in 0..3 {
                bytes.extend_from_slice(&0f32.to_le_bytes()); // normal
            }
            for vertice in triangulo {
                for coordenada in vertice {
                    bytes.extend_from_slice(&coordenada.to_le_bytes());
                }
            }
            bytes.extend_from_slice(&[0, 0]); // atributos
        }
        bytes
    }

    fn caja_ascii() -> Vec<u8> {
        stl_ascii(&triangulos_de_caja(10.1, 20.25, 5.333333))
    }

    // ---------- tamaño ----------

    #[test]
    fn rechaza_un_archivo_vacio() {
        assert_eq!(
            validar_stl("pieza.stl", &[], LIMITE),
            Err(ErrorStl::ArchivoVacio)
        );
    }

    #[test]
    fn rechaza_un_archivo_mayor_al_limite() {
        let bytes = caja_ascii();

        assert_eq!(
            validar_stl("pieza.stl", &bytes, bytes.len() - 1),
            Err(ErrorStl::ArchivoMuyGrande)
        );
    }

    #[test]
    fn acepta_un_archivo_justo_en_el_limite() {
        let bytes = caja_ascii();

        assert!(validar_stl("pieza.stl", &bytes, bytes.len()).is_ok());
    }

    #[test]
    fn el_tamanio_se_revisa_antes_que_el_nombre() {
        // Con el nombre inválido también, el error que se informa es el de tamaño.
        assert_eq!(
            validar_stl("pieza.txt", &[], LIMITE),
            Err(ErrorStl::ArchivoVacio)
        );
        assert_eq!(
            validar_stl("pieza.txt", &[1u8; 20], 10),
            Err(ErrorStl::ArchivoMuyGrande)
        );
    }

    // ---------- nombre y extensión ----------

    #[test]
    fn rechaza_otra_extension() {
        assert_eq!(
            validar_stl("pieza.txt", &caja_ascii(), LIMITE),
            Err(ErrorStl::ExtensionIncorrecta)
        );
    }

    #[test]
    fn rechaza_un_nombre_que_es_solo_la_extension() {
        assert_eq!(
            validar_stl(".stl", &caja_ascii(), LIMITE),
            Err(ErrorStl::NombreInvalido)
        );
    }

    #[test]
    fn rechaza_un_nombre_vacio_o_que_termina_en_carpeta() {
        let bytes = caja_ascii();

        assert_eq!(validar_stl("", &bytes, LIMITE), Err(ErrorStl::NombreInvalido));
        assert_eq!(
            validar_stl("carpeta/", &bytes, LIMITE),
            Err(ErrorStl::NombreInvalido)
        );
    }

    #[test]
    fn rechaza_un_nombre_demasiado_largo() {
        let nombre = format!("{}.stl", "a".repeat(TAMANIO_MAX_NOMBRE));

        assert_eq!(
            validar_stl(&nombre, &caja_ascii(), LIMITE),
            Err(ErrorStl::NombreInvalido)
        );
    }

    #[test]
    fn rechaza_caracteres_de_control_en_el_nombre() {
        assert_eq!(
            validar_stl("pie\nza.stl", &caja_ascii(), LIMITE),
            Err(ErrorStl::NombreInvalido)
        );
    }

    // ---------- contenido ----------

    #[test]
    fn rechaza_un_archivo_que_no_es_un_stl() {
        assert_eq!(
            validar_stl("pieza.stl", b"esto no es un stl", LIMITE),
            Err(ErrorStl::StlInvalido)
        );
    }

    #[test]
    fn rechaza_un_stl_sin_triangulos() {
        let bytes = b"solid vacio\nendsolid vacio\n";

        assert_eq!(
            validar_stl("pieza.stl", bytes, LIMITE),
            Err(ErrorStl::SinTriangulos)
        );
    }

    #[test]
    fn rechaza_una_pieza_sin_volumen() {
        // Todos los puntos en el mismo plano: alto = 0.
        let plana = stl_ascii(&triangulos_de_caja(10.0, 10.0, 0.0));

        assert_eq!(
            validar_stl("pieza.stl", &plana, LIMITE),
            Err(ErrorStl::SinVolumen)
        );
    }

    #[test]
    fn rechaza_una_medida_que_al_redondear_queda_en_cero() {
        // 0,004 mm de alto: no sirve para imprimir y la base la rechazaría.
        let finita = stl_ascii(&triangulos_de_caja(10.0, 10.0, 0.004));

        assert_eq!(
            validar_stl("pieza.stl", &finita, LIMITE),
            Err(ErrorStl::SinVolumen)
        );
    }

    #[test]
    fn rechaza_coordenadas_que_no_son_numeros() {
        let mut triangulos = triangulos_de_caja(10.0, 20.0, 5.0);
        triangulos[0][0][0] = f32::NAN;
        let bytes = stl_binario("modelo", &triangulos);

        assert_eq!(
            validar_stl("pieza.stl", &bytes, LIMITE),
            Err(ErrorStl::CoordenadasInvalidas)
        );
    }

    // ---------- códigos HTTP ----------

    #[test]
    fn cada_error_tiene_su_codigo_http() {
        let esperados = [
            (ErrorStl::NombreInvalido, 400),
            (ErrorStl::ExtensionIncorrecta, 400),
            (ErrorStl::ArchivoVacio, 400),
            (ErrorStl::ArchivoMuyGrande, 413),
            (ErrorStl::StlInvalido, 422),
            (ErrorStl::SinTriangulos, 422),
            (ErrorStl::CoordenadasInvalidas, 422),
            (ErrorStl::SinVolumen, 422),
        ];

        for (error, codigo) in esperados {
            assert_eq!(error.codigo_http(), codigo);
        }
    }
}