//! STL file validation module.
//! 
//! Validates STL files for the LMA 3D printer management system.
//! Handles size checks, name validation, extension checking,
//! and geometric validation of STL triangle meshes.

use std::io::Cursor;
use stl_io::IndexedMesh;

const MAX_FILENAME_LENGTH: usize = 255;
const STL_EXTENSION: &str = ".stl";
const HEADER_SIZE: usize = 80;
const TRIANGLE_SIZE: usize = 4;
const BYTES_PER_TRIANGLE: u64 = 50;

// Struct containing metadata about a validated STL file
#[derive(Debug, Clone, PartialEq)]
pub struct StlMetadata {
    pub name: String,
    pub file_size_bytes: usize,
    pub width: f64,
    pub depth: f64,
    pub alto: f64,
}

// Enum for STL validation errors
#[derive(Debug, PartialEq)]
pub enum StlError {
    InvalidName,
    IncorrectExtension,
    EmptyFile,
    FileTooLarge,
    InvalidStl,
    NoTriangles,
    InvalidCoordinates,
    NoVolume,
}

impl std::fmt::Display for StlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StlError::InvalidName => write!(f, "The file name is not valid"),
            StlError::IncorrectExtension => write!(f, "The file must have .stl extension"),
            StlError::EmptyFile => write!(f, "The file is empty"),
            StlError::FileTooLarge => write!(f, "The file exceeds the maximum allowed size"),
            StlError::InvalidStl => write!(f, "Could not read the STL file"),
            StlError::NoTriangles => write!(f, "The file does not contain triangles"),
            StlError::InvalidCoordinates => write!(f, "The model has invalid coordinates"),
            StlError::NoVolume => write!(f, "The model has a dimension equal to zero"),
        }
    }
}

impl StlError {
    /// HTTP code corresponding to each error.
    #[allow(dead_code)]
    pub fn http_code(&self) -> u16 {
        match self {
            StlError::InvalidName | StlError::IncorrectExtension | StlError::EmptyFile => {
                400
            }

            StlError::FileTooLarge => 413,

            StlError::InvalidStl
            | StlError::NoTriangles
            | StlError::InvalidCoordinates
            | StlError::NoVolume => 422,
        }
    }
}

impl std::error::Error for StlError {}

// Validation result type containing metadata about the STL file
pub type StlValidationResult = Result<StlMetadata, StlError>;

// Deep validation of an STL file, returning metadata and error type.
pub fn validate_stl(
    file_name: &str,
    bytes: &[u8],
    max_size: usize,
) -> Result<StlMetadata, StlError> {
    if bytes.is_empty() {
        return Err(StlError::EmptyFile);
    }

    if bytes.len() > max_size {
        return Err(StlError::FileTooLarge);
    }

    let name = clean_name(file_name)?;

// A file called only ".stl" has no real name.
    if name.to_lowercase() == STL_EXTENSION {
        return Err(StlError::InvalidName);
    }

    if !name.to_lowercase().ends_with(STL_EXTENSION) {
        return Err(StlError::IncorrectExtension);
    }

    let malla = read_stl(bytes)?;

    if malla.faces.is_empty() {
        return Err(StlError::NoTriangles);
    }

    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];

    for cara in &malla.faces {
        for indice in cara.vertices {
            let vertex = malla.vertices[indice];

            for axis in 0..3 {
                let coordinate = vertex.0[axis];

                if !coordinate.is_finite() {
                    return Err(StlError::InvalidCoordinates);
                }

                if coordinate < min[axis] {
                    min[axis] = coordinate;
                }

                if coordinate > max[axis] {
                    max[axis] = coordinate;
                }
            }
        }
    }

    let width = max[0] - min[0];
    let depth = max[1] - min[1];
    let alto = max[2] - min[2];

    if !width.is_finite() || !depth.is_finite() || !alto.is_finite() {
        return Err(StlError::InvalidCoordinates);
    }

    let width = round_to_hundredths(width);
    let depth = round_to_hundredths(depth);
    let alto = round_to_hundredths(alto);

    if width <= 0.0 || depth <= 0.0 || alto <= 0.0 {
        return Err(StlError::NoVolume);
    }

    Ok(StlMetadata {
        name,
        file_size_bytes: bytes.len(),
        width,
        depth,
        alto,
    })
}

fn round_to_hundredths(valor: f32) -> f64 {
    (f64::from(valor) * 100.0).round() / 100.0
}

fn clean_name(name: &str) -> Result<String, StlError> {
    let name = name.rsplit(['/', '\\']).next().unwrap_or("").trim();

    if name.is_empty()
        || name.chars().count() > MAX_FILENAME_LENGTH
        || name.chars().any(|c| c.is_control())
    {
        return Err(StlError::InvalidName);
    }

    Ok(name.to_string())
}

fn read_stl(bytes: &[u8]) -> Result<IndexedMesh, StlError> {
    if has_binary_format(bytes) && bytes.starts_with(b"solid") {
        let mut corregido = bytes.to_vec();
        corregido[0] = b' ';
        return stl_io::read_stl(&mut Cursor::new(corregido)).map_err(|_| StlError::InvalidStl);
    }

    stl_io::read_stl(&mut Cursor::new(bytes)).map_err(|_| StlError::InvalidStl)
}

fn has_binary_format(bytes: &[u8]) -> bool {
    let inicio_de_triangulos = HEADER_SIZE + TRIANGLE_SIZE;

    if bytes.len() < inicio_de_triangulos {
        return false;
    }

    let cantidad = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]);

    let tamanio_esperado =
        inicio_de_triangulos as u64 + u64::from(cantidad) * BYTES_PER_TRIANGLE;

    bytes.len() as u64 >= tamanio_esperado
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: usize = 1_000_000;

    type Triangle = [[f32; 3]; 3];

    /// Los 12 triángulos de una caja con una esquina en el origen.
    fn triangle_of_box(width: f32, depth: f32, alto: f32) -> Vec<Triangle> {
        let v = [
            [0.0, 0.0, 0.0],
            [width, 0.0, 0.0],
            [width, depth, 0.0],
            [0.0, depth, 0.0],
            [0.0, 0.0, alto],
            [width, 0.0, alto],
            [width, depth, alto],
            [0.0, depth, alto],
        ];
        let faces = [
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
        faces.iter().map(|&(a, b, c)| [v[a], v[b], v[c]]).collect()
    }

    fn stl_ascii(triangles: &[Triangle]) -> Vec<u8> {
        let mut text = String::from("solid prueba
");
        for triangle in triangles {
            text.push_str("facet normal 0 0 -1
 outer loop
");
            for v in triangle {
                text.push_str(&format!("  vertex {} {} {}
", v[0], v[1], v[2]));
            }
            text.push_str(" endloop
endfacet
");
        }
        text.push_str("endsolid prueba
");
        text.into_bytes()
    }

    /// STL binario: 80 bytes de encabezado, 4 de cantidad y 50 por triángulo.
    fn stl_binario(header: &str, triangles: &[Triangle]) -> Vec<u8> {
        let mut bytes = vec![0u8; HEADER_SIZE];
        bytes[..header.len()].copy_from_slice(header.as_bytes());
        bytes.extend_from_slice(&(triangles.len() as u32).to_le_bytes());
        for triangle in triangles {
            for _ in 0..3 {
                bytes.extend_from_slice(&0f32.to_le_bytes()); // normal
            }
            for vertex in triangle {
                for coordinate in vertex {
                    bytes.extend_from_slice(&coordinate.to_le_bytes());
                }
            }
        }
        bytes
    }

    fn ascii_box() -> Vec<u8> {
        stl_ascii(&triangle_of_box(10.1, 20.25, 5.333333))
    }

    // ---------- size ----------

    #[test]
    fn rejects_empty_file() {
        assert_eq!(
            validate_stl("pieza.stl", &[], LIMIT),
            Err(StlError::EmptyFile)
        );
    }

    #[test]
    fn rejects_file_greater_than_limit() {
        let bytes = ascii_box();

        assert_eq!(
            validate_stl("pieza.stl", &bytes, bytes.len() - 1),
            Err(StlError::FileTooLarge)
        );
    }

    #[test]
    fn accepts_file_just_at_limit() {
        let bytes = ascii_box();

        assert!(validate_stl("pieza.stl", &bytes, bytes.len()).is_ok());
    }

    // Size is checked before name
    #[test]
    fn size_checked_before_name() {
        // With invalid name too, the error reported is size.
        assert_eq!(
            validate_stl("pieza.txt", &[], LIMIT),
            Err(StlError::EmptyFile)
        );
        assert_eq!(
            validate_stl("pieza.txt", &[1u8; 20], 10),
            Err(StlError::FileTooLarge)
        );
    }

    // ---------- name and extension ----------

    #[test]
    fn rejects_wrong_extension() {
        assert_eq!(
            validate_stl("pieza.txt", &ascii_box(), LIMIT),
            Err(StlError::IncorrectExtension)
        );
    }

    #[test]
    fn rejects_name_that_is_only_the_extension() {
        assert_eq!(
            validate_stl(".stl", &ascii_box(), LIMIT),
            Err(StlError::InvalidName)
        );
    }

    #[test]
    fn rejects_empty_or_folder_ending_name() {
        let bytes = ascii_box();

        assert_eq!(validate_stl("", &bytes, LIMIT), Err(StlError::InvalidName));
        assert_eq!(
            validate_stl("carpeta/", &bytes, LIMIT),
            Err(StlError::InvalidName)
        );
    }

    #[test]
    fn rejects_name_greater_than_limit() {
        let name = format!("{}.stl", "a".repeat(MAX_FILENAME_LENGTH));

        assert_eq!(
            validate_stl(&name, &ascii_box(), LIMIT),
            Err(StlError::InvalidName)
        );
    }

    #[test]
    fn rejects_control_characters_in_name() {
        assert_eq!(
            validate_stl("pie
za.stl", &ascii_box(), LIMIT),
            Err(StlError::InvalidName)
        );
    }

    // ---------- content ----------

    #[test]
    fn rejects_not_valid_stl() {
        assert_eq!(
            validate_stl("pieza.stl", b"esto no es un stl", LIMIT),
            Err(StlError::InvalidStl)
        );
    }

    #[test]
    fn rejects_stl_without_triangles() {
        let bytes = b"solid vacio
endsolid vacio
";

        assert_eq!(
            validate_stl("pieza.stl", bytes, LIMIT),
            Err(StlError::NoTriangles)
        );
    }

    #[test]
    fn rejects_piece_without_volume() {
        // Todos los puntos en el mismo plano: alto = 0.
        let plana = stl_ascii(&triangle_of_box(10.0, 10.0, 0.0));

        assert_eq!(
            validate_stl("pieza.stl", &plana, LIMIT),
            Err(StlError::NoVolume)
        );
    }

    #[test]
    fn rejects_a_measure_that_rounds_to_zero() {
        // 0,004 mm de alto: no sirve para imprimir y la base la rechazaría.
        let finita = stl_ascii(&triangle_of_box(10.0, 10.0, 0.004));

        assert_eq!(
            validate_stl("pieza.stl", &finita, LIMIT),
            Err(StlError::NoVolume)
        );
    }
    
    #[test]
    #[ignore]
    fn rejects_invalid_coordinates() {
        let mut triangulos = triangle_of_box(10.0, 20.0, 5.0);
        triangulos[0][0][0] = f32::NAN;
        let bytes = stl_binario("modelo", &triangulos);

        assert_eq!(
            validate_stl("pieza.stl", &bytes, LIMIT),
            Err(StlError::InvalidCoordinates)
        );
    }

    // ---------- HTTP status codes ----------

    #[test]
    fn each_error_has_its_http_code() {
        let expected = [
            (StlError::InvalidName, 400),
            (StlError::IncorrectExtension, 400),
            (StlError::EmptyFile, 400),
            (StlError::FileTooLarge, 413),

            (StlError::InvalidStl, 422),
            (StlError::NoTriangles, 422),
            (StlError::InvalidCoordinates, 422),
            (StlError::NoVolume, 422),
        ];

        for (error, code) in expected {
            assert_eq!(error.http_code(), code);
        }
    }
}
