use std::collections::HashMap;

use sqlx::query::QueryAs;
use sqlx::sqlite::SqliteArguments;
use sqlx::{AssertSqlSafe, Sqlite, SqliteConnection};

use super::Database;
use super::notifications::insert_notification;
use crate::slicer::stl_file::{ FileKey, StlFile};
use crate::models::print_request::{ticket_code, NewPrintRequest, Piece, PrintParameters, PrintRequest, PrintRequestDetail, UpdatedParameters};

#[cfg(test)]
use crate::models::print_request::{NewPrintFile};
use crate::slicer::gcode_info::{estimated_minutes, filament_mm};
use crate::slicer::slicer::SlicingParameters;
use crate::utils::error::ApplicationError;

use std::ffi::{c_char, c_int, c_void};
// Externo usado para el cargado de datos eficiente
unsafe extern "C" {
    fn sqlite3_blob_open(
        db: *mut c_void,
        z_db: *const c_char,
        z_table: *const c_char,
        z_column: *const c_char,
        i_row: i64,
        flags: c_int,
        pp_blob: *mut *mut c_void,
    ) -> c_int;
    fn sqlite3_blob_write(
        blob: *mut c_void,
        z: *const c_void,
        n: c_int,
        i_offset: c_int,
    ) -> c_int;
    fn sqlite3_blob_close(blob: *mut c_void) -> c_int;
}
/// Columnas que se insertan al crear una solicitud (sin id ni created_at, que los pone SQLite).
const INSERT_COLUMNS: &str = "name, email, description, material, layer_height, \
     infill_percent, infill_pattern, supports, orientation, quality, params_unknown";
const INSERT_PLACEHOLDERS: &str = "?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?";
/// Columnas que se leen de vuelta: los campos de `PrintRequestRow`.
const REQUEST_COLUMNS: &str = "id, name, email, description, created_at, status, material, \
     layer_height, infill_percent, infill_pattern, supports, orientation, quality, params_unknown, \
     material_updated, layer_height_updated, infill_percent_updated, infill_pattern_updated, \
     supports_updated, orientation_updated, quality_updated";

/// Una fila de `print_requests`. Es un struct y no una tupla porque sqlx no lee tuplas
/// de más de 16 columnas. Los nombres de los campos son los de las columnas.
#[derive(sqlx::FromRow)]
struct PrintRequestRow {
    id: i64,
    name: String,
    email: String,
    description: String,
    created_at: String,
    status: String,
    material: Option<String>,
    layer_height: Option<f64>,
    infill_percent: Option<i64>,
    infill_pattern: Option<String>,
    supports: Option<bool>,
    orientation: Option<String>,
    quality: Option<String>,
    params_unknown: bool,
    material_updated: Option<String>,
    layer_height_updated: Option<f64>,
    infill_percent_updated: Option<i64>,
    infill_pattern_updated: Option<String>,
    supports_updated: Option<bool>,
    orientation_updated: Option<String>,
    quality_updated: Option<String>,
}

fn row_to_print_request(row: PrintRequestRow) -> PrintRequest {
    PrintRequest {
        id: row.id,
        name: row.name,
        email: row.email,
        description: row.description,
        created_at: row.created_at,
        status: row.status,
        parameters: PrintParameters {
            material: row.material,
            layer_height: row.layer_height,
            infill_percent: row.infill_percent,
            infill_pattern: row.infill_pattern,
            supports: row.supports,
            orientation: row.orientation,
            quality: row.quality,
            params_unknown: row.params_unknown,
        },
        updated_parameters: UpdatedParameters {
            material: row.material_updated,
            layer_height: row.layer_height_updated,
            infill_percent: row.infill_percent_updated,
            infill_pattern: row.infill_pattern_updated,
            supports: row.supports_updated,
            orientation: row.orientation_updated,
            quality: row.quality_updated,
        },
    }
}

/// Liga los campos de una solicitud nueva a los placeholders de `INSERT_COLUMNS`,
/// en el mismo orden. Se usa en las dos variantes de inserción.
fn bind_new_request<'q, O>(
    query: QueryAs<'q, Sqlite, O, SqliteArguments>,
    new_request: &'q NewPrintRequest,
) -> QueryAs<'q, Sqlite, O, SqliteArguments> {
    let parameters = &new_request.parameters;
    query
        .bind(&new_request.name)
        .bind(&new_request.email)
        .bind(&new_request.description)
        .bind(parameters.material.as_deref())
        .bind(parameters.layer_height)
        .bind(parameters.infill_percent)
        .bind(parameters.infill_pattern.as_deref())
        .bind(parameters.supports)
        .bind(parameters.orientation.as_deref())
        .bind(parameters.quality.as_deref())
        .bind(parameters.params_unknown)
}

/// Columnas que se leen de un archivo, en el orden de `StlFileRow`. El STL no se trae:
/// solo su tamaño, para no cargar los bytes cuando no hacen falta.
pub(super) const FILE_COLUMNS: &str = "print_request_id, file_number, file_name, length(stl), \
     created_at, slicing_status, slicing_error, gcode_origin, estimated_minutes";

type StlFileRow = (
    i64,            // print_request_id
    i64,            // file_number
    String,         // file_name
    i64,            // size_bytes
    String,         // created_at
    String,         // slicing_status
    Option<String>, // slicing_error
    String,         // gcode_origin
    Option<f64>,    // estimated_minutes
);

fn row_to_stl_file(
    (
        print_request_id,
        file_number,
        file_name,
        size_bytes,
        created_at,
        slicing_status,
        slicing_error,
        gcode_origin,
        estimated_minutes,
    ): StlFileRow,
) -> StlFile {
    StlFile {
        print_request_id,
        file_number,
        file_name,
        size_bytes,
        created_at,
        slicing_status,
        slicing_error,
        gcode_origin,
        estimated_minutes,
    }
}

const PIECE_COLUMNS: &str = "print_request_id, piece_number, file_number, status";

type PieceRow = (i64, i64, i64, String);

type SlicingParametersRow = (Option<f64>, Option<i64>, Option<String>, Option<bool>);

fn row_to_piece((_, piece_number, file_number, status): PieceRow) -> Piece {
    Piece {
        piece_number,
        file_number,
        status,
    }
}

impl Database {

    pub fn list_print_requests(&self) -> Result<Vec<PrintRequest>, ApplicationError> {
        let list_query =
            format!("SELECT {REQUEST_COLUMNS} FROM print_requests ORDER BY id DESC");
        let rows: Vec<PrintRequestRow> = self.runtime.block_on(
            sqlx::query_as(AssertSqlSafe(list_query))
            .fetch_all(&self.pool),
        )?;
        Ok(rows.into_iter().map(row_to_print_request).collect())
    }

    /// Todas las solicitudes con sus archivos y piezas. Son tres consultas en total
    /// (no tres por solicitud): se traen todos los archivos y piezas y se reparten acá.
    pub fn list_print_requests_with_files(&self) -> Result<Vec<PrintRequestDetail>, ApplicationError> {
        let requests = self.list_print_requests()?;

        let files_query = format!("SELECT {FILE_COLUMNS} FROM print_files ORDER BY print_request_id, file_number");
        let pieces_query = format!("SELECT {PIECE_COLUMNS} FROM pieces ORDER BY print_request_id, piece_number");
        let (file_rows, piece_rows): (Vec<StlFileRow>, Vec<PieceRow>) = self.runtime.block_on(async {
            let files = sqlx::query_as(AssertSqlSafe(files_query)).fetch_all(&self.pool).await?;
            let pieces = sqlx::query_as(AssertSqlSafe(pieces_query)).fetch_all(&self.pool).await?;
            Ok::<_, sqlx::Error>((files, pieces))
        })?;

        let mut files_by_request: HashMap<i64, Vec<StlFile>> = HashMap::new();
        for row in file_rows {
            files_by_request.entry(row.0).or_default().push(row_to_stl_file(row));
        }
        let mut pieces_by_request: HashMap<i64, Vec<Piece>> = HashMap::new();
        for row in piece_rows {
            pieces_by_request.entry(row.0).or_default().push(row_to_piece(row));
        }

        Ok(requests
            .into_iter()
            .map(|request| {
                let files = files_by_request.remove(&request.id).unwrap_or_default();
                let pieces = pieces_by_request.remove(&request.id).unwrap_or_default();
                (request, files, pieces)
            })
            .collect())
    }

    /// Guarda los ajustes del laboratorio y pisa los anteriores (un campo en `None` queda
    /// sin ajuste). Los del solicitante no se tocan. Se puede hasta que alguna pieza
    /// empieza a imprimirse. Devuelve los archivos que hay que volver a laminar.
    pub fn update_print_parameters(
        &self,
        print_request_id: i64,
        updated: &UpdatedParameters,
    ) -> Result<Vec<FileKey>, ApplicationError> {
        self.runtime.block_on(async {
            let mut transaction = self.pool.begin().await?;

            let before = slicing_parameters(&mut transaction, print_request_id)
                .await?
                .ok_or_else(|| ApplicationError::NotFound(format!("la solicitud {}", print_request_id)))?;

            let (started,): (i64,) = sqlx::query_as(
                "SELECT COUNT(*) FROM pieces \
                 WHERE print_request_id = ? AND status IN ('en_ejecucion', 'finalizada')",
            )
            .bind(print_request_id)
            .fetch_one(&mut *transaction)
            .await?;
            if started > 0 {
                return Err(ApplicationError::Conflict(
                    "no se pueden cambiar los parámetros: una pieza ya empezó a imprimirse".to_string(),
                ));
            }

            sqlx::query(
                "UPDATE print_requests SET material_updated = ?, layer_height_updated = ?, \
                    infill_percent_updated = ?, infill_pattern_updated = ?, supports_updated = ?, \
                    orientation_updated = ?, quality_updated = ? \
                 WHERE id = ?",
            )
            .bind(updated.material.as_deref())
            .bind(updated.layer_height)
            .bind(updated.infill_percent)
            .bind(updated.infill_pattern.as_deref())
            .bind(updated.supports)
            .bind(updated.orientation.as_deref())
            .bind(updated.quality.as_deref())
            .bind(print_request_id)
            .execute(&mut *transaction)
            .await?;

            // Si cambió algo que usa el slicer, los G-code automáticos quedan viejos: vuelven
            // a 'pending' (si el servidor se reinicia, se retoman) y se devuelven para laminar.
            let mut to_slice = Vec::new();
            if slicing_parameters(&mut transaction, print_request_id).await?.as_ref() != Some(&before) {
                let files: Vec<(i64,)> = sqlx::query_as(
                    "UPDATE print_files SET slicing_status = 'pending', slicing_error = NULL \
                     WHERE print_request_id = ? AND gcode_origin = 'auto' RETURNING file_number",
                )
                .bind(print_request_id)
                .fetch_all(&mut *transaction)
                .await?;
                to_slice = files
                    .into_iter()
                    .map(|(file_number,)| FileKey { print_request_id, file_number })
                    .collect();
            }

            transaction.commit().await?;
            Ok(to_slice)
        })
    }

    /// Los parámetros con los que se lamina la solicitud, o `None` si no existe.
    pub fn get_slicing_parameters(
        &self,
        print_request_id: i64,
    ) -> Result<Option<SlicingParameters>, ApplicationError> {
        self.runtime.block_on(async {
            let mut connection = self.pool.acquire().await?;
            Ok(slicing_parameters(&mut connection, print_request_id).await?)
        })
    }

    /// Solo para los tests: agrega un archivo, con el número siguiente, a una solicitud
    /// ya creada. En la aplicación los archivos se guardan junto con la solicitud
    /// (ver `create_print_request_with_files`).
    #[cfg(test)]
    pub fn save_stl(
        &self,
        print_request_id: i64,
        file_name: &str,
        bytes: &[u8],
    ) -> Result<StlFile, ApplicationError> {
        let query = format!(
            "INSERT INTO print_files (print_request_id, file_number, file_name, stl) \
             VALUES (?1, (SELECT COALESCE(MAX(file_number), 0) + 1 FROM print_files \
                          WHERE print_request_id = ?1), ?2, ?3) \
             RETURNING {FILE_COLUMNS}"
        );
        let row: StlFileRow = self.runtime.block_on(
            sqlx::query_as(AssertSqlSafe(query))
                .bind(print_request_id)
                .bind(file_name)
                .bind(bytes)
                .fetch_one(&self.pool),
        )?;
        Ok(row_to_stl_file(row))
    }

    pub fn get_file(&self, key: FileKey) -> Result<Option<StlFile>, ApplicationError> {
        let query = format!(
            "SELECT {FILE_COLUMNS} FROM print_files WHERE print_request_id = ? AND file_number = ?"
        );
        let row: Option<StlFileRow> = self.runtime.block_on(
            sqlx::query_as(AssertSqlSafe(query))
                .bind(key.print_request_id)
                .bind(key.file_number)
                .fetch_optional(&self.pool),
        )?;
        Ok(row.map(row_to_stl_file))
    }

    pub fn get_stl(&self, key: FileKey) -> Result<Option<Vec<u8>>, ApplicationError> {
        let row: Option<(Vec<u8>,)> = self.runtime.block_on(
            sqlx::query_as(
                "SELECT stl FROM print_files WHERE print_request_id = ? AND file_number = ?",
            )
            .bind(key.print_request_id)
            .bind(key.file_number)
            .fetch_optional(&self.pool),
        )?;
        Ok(row.map(|(stl,)| stl))
    }

    #[cfg(test)]
    pub fn get_gcode(&self, key: FileKey) -> Result<Option<String>, ApplicationError> {
        let row: Option<(Option<String>,)> = self.runtime.block_on(
            sqlx::query_as(
                "SELECT gcode FROM print_files WHERE print_request_id = ? AND file_number = ?",
            )
            .bind(key.print_request_id)
            .bind(key.file_number)
            .fetch_optional(&self.pool),
        )?;
        Ok(row.and_then(|(gcode,)| gcode))
    }

    /// Guarda el G-code que generó el slicer, con la duración que trae escrita. Si mientras
    /// tanto un operador subió el suyo, no se toca: el del operador siempre gana.
    ///
    /// Las sugerencias sin confirmar de ese archivo se descartan, porque se calcularon sin
    /// saber cuánto dura: la agenda las vuelve a proponer con la duración real.
    pub fn save_gcode(&self, key: FileKey, gcode: &str) -> Result<(), ApplicationError> {
        self.runtime.block_on(async {
            let mut transaction = self.pool.begin().await?;
            let updated = sqlx::query(
                "UPDATE print_files \
                    SET gcode = ?, estimated_minutes = ?, filament_mm = ?, slicing_status = 'done', slicing_error = NULL \
                    WHERE print_request_id = ? AND file_number = ? AND gcode_origin = 'auto'",
            )
            .bind(gcode)
            .bind(estimated_minutes(gcode))
            .bind(filament_mm(gcode))
            .bind(key.print_request_id)
            .bind(key.file_number)
            .execute(&mut *transaction)
            .await?;
            if updated.rows_affected() > 0 {
                sqlx::query(
                    "DELETE FROM agenda_entries \
                     WHERE result IS NULL AND confirmed_at IS NULL AND print_request_id = ?1 \
                       AND piece_number IN (SELECT piece_number FROM pieces \
                                            WHERE print_request_id = ?1 AND file_number = ?2)",
                )
                .bind(key.print_request_id)
                .bind(key.file_number)
                .execute(&mut *transaction)
                .await?;
            }
            transaction.commit().await?;
            Ok::<_, sqlx::Error>(())
        })?;
        Ok(())
    }

    pub fn save_slicing_error(&self, key: FileKey, message: &str) -> Result<(), ApplicationError> {
        self.runtime.block_on(
            sqlx::query(
                "UPDATE print_files SET slicing_status = 'error', slicing_error = ? \
                    WHERE print_request_id = ? AND file_number = ? AND gcode_origin = 'auto'",
            )
            .bind(message)
            .bind(key.print_request_id)
            .bind(key.file_number)
            .execute(&self.pool),
        )?;
        Ok(())
    }

    pub fn pending_stl_keys(&self) -> Result<Vec<FileKey>, ApplicationError> {
        let rows: Vec<(i64, i64)> = self.runtime.block_on(
            sqlx::query_as(
                "SELECT print_request_id, file_number FROM print_files \
                 WHERE slicing_status = 'pending' ORDER BY print_request_id, file_number",
            )
            .fetch_all(&self.pool),
        )?;
        Ok(rows
            .into_iter()
            .map(|(print_request_id, file_number)| FileKey {
                print_request_id,
                file_number,
            })
            .collect())
    }

    ///Creates an ID for the print_request and it('s) file(s)
    pub fn create_empty_print_request(
        &self,
        new_request: &NewPrintRequest,
    ) -> Result<PrintRequest, ApplicationError> {
        let request_row: PrintRequestRow = self.runtime.block_on(async {
            let mut transaction = self.pool.begin().await?;

            let query = format!(
                "INSERT INTO print_requests ({INSERT_COLUMNS}) VALUES ({INSERT_PLACEHOLDERS}) \
                 RETURNING {REQUEST_COLUMNS}"
            );
            let row: PrintRequestRow =
                bind_new_request(sqlx::query_as(AssertSqlSafe(query)), new_request)
                    .fetch_one(&mut *transaction)
                    .await?;

            let ticket = ticket_code(row.id, &row.created_at);
            let subject = format!("Recibimos tu solicitud {}", ticket);
            let body = format!(
                "Hola {}: recibimos tu solicitud de impresión {}. \
                 Cuando empecemos a imprimirla y cuando esté lista para retirar te vamos a avisar por este medio.",
                new_request.name,
                ticket,
            );
            insert_notification(
                &mut transaction,
                row.id,
                "recibida",
                None,
                &new_request.email,
                &subject,
                &body,
            )
                .await?;

            transaction.commit().await?;
            Ok::<_, sqlx::Error>(row)
        })?;
        Ok(row_to_print_request(request_row))
    }

    /// Creates a row in `print_files` for the upload
    /// Crea la fila en `print_files` pre-alocando `total_size` bytes con `zeroblob`
    /// y sus `copies` piezas en una transacción.
    pub fn create_empty_stl_file(
        &self,
        print_request_id: i64,
        file_name: &str,
        total_size: u32,
        copies: u32,
    ) -> Result<(i64, FileKey), ApplicationError> {
        self.runtime.block_on(async {
            let mut tx = self.pool.begin().await?;

            let row: Option<(i64, i64)> = sqlx::query_as(
                "INSERT INTO print_files (print_request_id, file_number, file_name, stl) \
                 SELECT ?1, COALESCE((SELECT MAX(file_number) FROM print_files WHERE print_request_id = ?1), 0) + 1, ?2, zeroblob(?3) \
                 WHERE EXISTS (SELECT 1 FROM print_requests WHERE id = ?1) \
                 RETURNING rowid, file_number",
            )
                .bind(print_request_id)
                .bind(file_name)
                .bind(i64::from(total_size))
                .fetch_optional(&mut *tx)
                .await?;

            let (rowid, file_number) = row.ok_or_else(|| {
                ApplicationError::NotFound(format!("la solicitud {}", print_request_id))
            })?;

            for _ in 0..copies.max(1) {
                sqlx::query(
                    "INSERT INTO pieces (print_request_id, piece_number, file_number) \
                     VALUES (?1, (SELECT COALESCE(MAX(piece_number), 0) + 1 FROM pieces \
                                  WHERE print_request_id = ?1), ?2)",
                )
                    .bind(print_request_id)
                    .bind(file_number)
                    .execute(&mut *tx)
                    .await?;
            }

            tx.commit().await?;
            Ok((
                rowid,
                FileKey {
                    print_request_id,
                    file_number,
                },
            ))
        })
    }

    /// Escribe `chunk` en `offset` in-place usando SQLite Incremental BLOB I/O (O(1)).
    pub fn append_stl_chunk(
        &self,
        rowid: i64,
        offset: u64,
        chunk: &[u8],
    ) -> Result<(), ApplicationError> {
        let n = c_int::try_from(chunk.len())
            .map_err(|_| ApplicationError::BadRequest("chunk demasiado grande".into()))?;
        let off = c_int::try_from(offset)
            .map_err(|_| ApplicationError::BadRequest("offset fuera de rango".into()))?;

        self.runtime.block_on(async {
            let mut conn = self.pool.acquire().await?;
            let mut handle = conn.lock_handle().await?;
            let db = handle.as_raw_handle().as_ptr().cast::<c_void>();

            let mut blob: *mut c_void = std::ptr::null_mut();
            let rc_open = unsafe {
                sqlite3_blob_open(
                    db,
                    c"main".as_ptr(),
                    c"print_files".as_ptr(),
                    c"stl".as_ptr(),
                    rowid,
                    1,
                    &mut blob,
                )
            };
            if rc_open != 0 || blob.is_null() {
                return Err(ApplicationError::NotFound(format!("el archivo {}", rowid)));
            }

            let rc_write =
                unsafe { sqlite3_blob_write(blob, chunk.as_ptr().cast::<c_void>(), n, off) };
            unsafe { sqlite3_blob_close(blob) };

            if rc_write != 0 {
                return Err(ApplicationError::BadRequest(format!(
                    "error escribiendo en archivo {} offset {} (código SQLite {})",
                    rowid, offset, rc_write
                )));
            }
            Ok(())
        })
    }
    pub fn get_transfer_download_info(
        &self,
        key: FileKey,
        is_gcode: bool,
    ) -> Result<Option<(i64, String, i64)>, ApplicationError> {
        let query = if is_gcode {
            "SELECT rowid, file_name, length(CAST(gcode AS BLOB)) FROM print_files \
             WHERE print_request_id = ? AND file_number = ? AND gcode IS NOT NULL"
        } else {
            "SELECT rowid, file_name, length(stl) FROM print_files \
             WHERE print_request_id = ? AND file_number = ?"
        };

        let row: Option<(i64, String, Option<i64>)> = self.runtime.block_on(
            sqlx::query_as(query)
                .bind(key.print_request_id)
                .bind(key.file_number)
                .fetch_optional(&self.pool),
        )?;

        Ok(row.and_then(|(id, name, len)| len.map(|l| (id, name, l))))
    }

    pub fn get_transfer_chunk(
        &self,
        rowid: i64,
        is_gcode: bool,
        offset: u64,
        len: usize,
    ) -> Result<Vec<u8>, ApplicationError> {
        let query = if is_gcode {
            "SELECT substr(CAST(gcode AS BLOB), ?, ?) FROM print_files WHERE rowid = ?"
        } else {
            "SELECT substr(stl, ?, ?) FROM print_files WHERE rowid = ?"
        };

        let row: Option<(Vec<u8>,)> = self.runtime.block_on(
            sqlx::query_as(query)
                .bind(offset as i64 + 1)
                .bind(len as i64)
                .bind(rowid)
                .fetch_optional(&self.pool),
        )?;
        row.map(|(bytes,)| bytes)
            .ok_or_else(|| ApplicationError::NotFound(format!("el archivo {}", rowid)))
    }
    ///Indicates the state of the file for the slicer
    pub fn mark_stl_ready(&self, rowid: i64) -> Result<Option<FileKey>, ApplicationError> {
        let row: Option<(i64, i64)> = self.runtime.block_on(
            sqlx::query_as(
                "UPDATE print_files \
                 SET slicing_status = 'pending', slicing_error = NULL \
                 WHERE rowid = ? \
                 RETURNING print_request_id, file_number",
            )
                .bind(rowid)
                .fetch_optional(&self.pool),
        )?;
        Ok(row.map(|(print_request_id, file_number)| FileKey {
            print_request_id,
            file_number,
        }))
    }
    #[cfg(test)]
    pub fn create_print_request(
        &self,
        new_request: &NewPrintRequest,
    ) -> Result<PrintRequest, ApplicationError> {
        let query = format!(
            "INSERT INTO print_requests ({INSERT_COLUMNS}) VALUES ({INSERT_PLACEHOLDERS}) \
             RETURNING {REQUEST_COLUMNS}"
        );
        let row: PrintRequestRow = self.runtime.block_on(
            bind_new_request(sqlx::query_as(AssertSqlSafe(query)), new_request).fetch_one(&self.pool),
        )?;
        Ok(row_to_print_request(row))
    }
    #[cfg(test)]
    pub fn create_print_request_with_files(
        &self,
        new_request: &NewPrintRequest,
        files: &[NewPrintFile],
    ) -> Result<PrintRequestDetail, ApplicationError> {
        let (request_row, file_rows, piece_rows) = self.runtime.block_on(async {
            let mut transaction = self.pool.begin().await?;

            let insert_request = format!(
                "INSERT INTO print_requests ({INSERT_COLUMNS}) VALUES ({INSERT_PLACEHOLDERS}) \
                 RETURNING {REQUEST_COLUMNS}"
            );
            let request_row: PrintRequestRow =
                bind_new_request(sqlx::query_as(AssertSqlSafe(insert_request)), new_request)
                    .fetch_one(&mut *transaction)
                    .await?;
            let request_id = request_row.id;

            let insert_file = format!(
                "INSERT INTO print_files (print_request_id, file_number, file_name, stl) \
                 VALUES (?, ?, ?, ?) RETURNING {FILE_COLUMNS}"
            );
            let insert_piece = format!(
                "INSERT INTO pieces (print_request_id, piece_number, file_number) \
                 VALUES (?, ?, ?) RETURNING {PIECE_COLUMNS}"
            );
            let mut file_rows: Vec<StlFileRow> = Vec::with_capacity(files.len());
            let mut piece_rows: Vec<PieceRow> = Vec::new();
            for (index, file) in files.iter().enumerate() {
                let file_number = index as i64 + 1;
                file_rows.push(
                    sqlx::query_as(AssertSqlSafe(insert_file.as_str()))
                        .bind(request_id)
                        .bind(file_number)
                        .bind(&file.file_name)
                        .bind(&file.bytes)
                        .fetch_one(&mut *transaction)
                        .await?,
                );
                for _ in 0..file.copies {
                    let piece_number = piece_rows.len() as i64 + 1;
                    piece_rows.push(
                        sqlx::query_as(AssertSqlSafe(insert_piece.as_str()))
                            .bind(request_id)
                            .bind(piece_number)
                            .bind(file_number)
                            .fetch_one(&mut *transaction)
                            .await?,
                    );
                }
            }

            let ticket = ticket_code(request_id, &request_row.created_at);
            let subject = format!("Recibimos tu solicitud {}", ticket);
            let body = format!(
                "Hola {}: recibimos tu solicitud de impresión {} ({} archivo/s, {} pieza/s). \
                 Cuando empecemos a imprimirla y cuando esté lista para retirar te vamos a avisar por este medio.",
                new_request.name,
                ticket,
                file_rows.len(),
                piece_rows.len(),
            );
            insert_notification(
                &mut transaction,
                request_id,
                "recibida",
                None,
                &new_request.email,
                &subject,
                &body,
            )
                .await?;

            transaction.commit().await?;
            Ok::<_, sqlx::Error>((request_row, file_rows, piece_rows))
        })?;
        Ok((
            row_to_print_request(request_row),
            file_rows.into_iter().map(row_to_stl_file).collect(),
            piece_rows.into_iter().map(row_to_piece).collect(),
        ))
    }
    pub fn count_files(&self, print_request_id: i64) -> Result<i64, ApplicationError> {
        let (count,): (i64,) = self.runtime.block_on(
            sqlx::query_as("SELECT COUNT(*) FROM print_files WHERE print_request_id = ?")
                .bind(print_request_id)
                .fetch_one(&self.pool),
        )?;
        Ok(count)
    }

    pub fn delete_pieces_for_file(&self, key: FileKey) -> Result<(), ApplicationError> {
        self.runtime.block_on(
            sqlx::query("DELETE FROM pieces WHERE print_request_id = ? AND file_number = ?")
                .bind(key.print_request_id)
                .bind(key.file_number)
                .execute(&self.pool),
        )?;
        Ok(())
    }
}

/// Los parámetros vigentes para el slicer: el ajuste del operador o, si no hay, el del solicitante.
async fn slicing_parameters(
    connection: &mut SqliteConnection,
    print_request_id: i64,
) -> Result<Option<SlicingParameters>, sqlx::Error> {
    let row: Option<SlicingParametersRow> = sqlx::query_as(
        "SELECT COALESCE(layer_height_updated, layer_height), \
                COALESCE(infill_percent_updated, infill_percent), \
                COALESCE(infill_pattern_updated, infill_pattern), \
                COALESCE(supports_updated, supports) \
         FROM print_requests WHERE id = ?",
    )
    .bind(print_request_id)
    .fetch_optional(connection)
    .await?;
    Ok(row.map(|(layer_height, infill_percent, infill_pattern, supports)| SlicingParameters {
        layer_height,
        infill_percent,
        infill_pattern,
        supports,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::{create_test_request, test_database, unknown_parameters};

    #[test]
    fn test_create_and_list_print_requests() {
        let database = test_database();
        let new_request = NewPrintRequest {
            name: "Ana".to_string(),
            email: "ana@fi.uba.ar".to_string(),
            description: "Engranaje".to_string(),
            parameters: unknown_parameters(),
        };

        let created = database.create_print_request(&new_request).unwrap();
        assert_eq!(created.name, "Ana");
        assert!(created.id > 0);

        let list = database.list_print_requests().unwrap();
        assert_eq!(list, vec![created]);
    }

    fn new_request() -> NewPrintRequest {
        NewPrintRequest {
            name: "Ana".to_string(),
            email: "ana@fi.uba.ar".to_string(),
            description: "Avión".to_string(),
            parameters: unknown_parameters(),
        }
    }

    fn new_file(file_name: &str, bytes: &[u8], copies: u32) -> NewPrintFile {
        NewPrintFile {
            file_name: file_name.to_string(),
            bytes: bytes.to_vec(),
            copies,
        }
    }

    fn key(print_request_id: i64, file_number: i64) -> FileKey {
        FileKey {
            print_request_id,
            file_number,
        }
    }

    #[test]
    fn test_create_print_request_with_files_creates_one_piece_per_copy() {
        let database = test_database();
        let files = [
            new_file("fuselaje.stl", b"solid f", 1),
            new_file("ala.stl", b"solid ala", 2),
            new_file("timon.stl", b"solid t", 1),
        ];

        let (request, saved_files, pieces) = database
            .create_print_request_with_files(&new_request(), &files)
            .unwrap();
        assert_eq!(request.status, "pendiente");

        let numbered: Vec<(i64, &str, i64)> = saved_files
            .iter()
            .map(|file| (file.file_number, file.file_name.as_str(), file.size_bytes))
            .collect();
        assert_eq!(
            numbered,
            vec![(1, "fuselaje.stl", 7), (2, "ala.stl", 9), (3, "timon.stl", 7)]
        );
        assert!(saved_files.iter().all(|file| file.slicing_status == "pending"));

        // Las dos alas son dos piezas (2 y 3) que apuntan al mismo archivo.
        let piece_files: Vec<(i64, i64)> = pieces
            .iter()
            .map(|piece| (piece.piece_number, piece.file_number))
            .collect();
        assert_eq!(piece_files, vec![(1, 1), (2, 2), (3, 2), (4, 3)]);
        assert!(pieces.iter().all(|piece| piece.status == "pendiente"));

        // El STL se guardó una sola vez por archivo, no una vez por pieza.
        let stored: (i64,) = database
            .runtime
            .block_on(sqlx::query_as("SELECT COUNT(*) FROM print_files").fetch_one(&database.pool))
            .unwrap();
        assert_eq!(stored.0, 3);

        assert_eq!(
            database.list_print_requests_with_files().unwrap(),
            vec![(request, saved_files, pieces)]
        );
    }

    #[test]
    fn test_update_print_parameters_keeps_the_requester_values() {
        let database = test_database();
        let (request, _, _) = database
            .create_print_request_with_files(&new_request(), &[new_file("a.stl", b"solid a", 1)])
            .unwrap();

        let first = UpdatedParameters {
            material: Some("PLA".to_string()),
            layer_height: Some(0.16),
            ..UpdatedParameters::default()
        };
        database.update_print_parameters(request.id, &first).unwrap();

        // Un ajuste nuevo pisa al anterior; lo que queda en blanco se borra.
        let second = UpdatedParameters {
            material: Some("ABS".to_string()),
            supports: Some(false),
            ..UpdatedParameters::default()
        };
        database.update_print_parameters(request.id, &second).unwrap();

        let saved = &database.list_print_requests().unwrap()[0];
        assert_eq!(saved.updated_parameters, second);
        assert_eq!(saved.parameters, request.parameters);

        assert!(matches!(
            database.update_print_parameters(999, &second),
            Err(ApplicationError::NotFound(_))
        ));
    }

    #[test]
    fn test_update_print_parameters_is_locked_once_a_piece_starts() {
        let database = test_database();
        let (request, _, _) = database
            .create_print_request_with_files(&new_request(), &[new_file("a.stl", b"solid a", 2)])
            .unwrap();
        database
            .runtime
            .block_on(
                sqlx::query("UPDATE pieces SET status = 'en_ejecucion' WHERE piece_number = 2")
                    .execute(&database.pool),
            )
            .unwrap();

        assert!(matches!(
            database.update_print_parameters(request.id, &UpdatedParameters::default()),
            Err(ApplicationError::Conflict(_))
        ));
    }

    #[test]
    fn test_update_print_parameters_returns_the_files_to_slice_again() {
        let database = test_database();
        let mut requested = new_request();
        requested.parameters.infill_percent = Some(20);
        requested.parameters.supports = Some(true);
        let (request, files, _) = database
            .create_print_request_with_files(
                &requested,
                &[new_file("a.stl", b"solid a", 1), new_file("b.stl", b"solid b", 1)],
            )
            .unwrap();
        let (auto, operator) = (files[0].key(), files[1].key());
        database.save_gcode(auto, "G1 slicer").unwrap();
        database
            .runtime
            .block_on(
                sqlx::query(
                    "UPDATE print_files SET slicing_status = 'done', gcode_origin = 'operador' \
                     WHERE print_request_id = ? AND file_number = ?",
                )
                .bind(operator.print_request_id)
                .bind(operator.file_number)
                .execute(&database.pool),
            )
            .unwrap();

        // Sin ajuste, se lamina con lo que pidió el solicitante.
        let parameters = database.get_slicing_parameters(request.id).unwrap().unwrap();
        assert_eq!((parameters.infill_percent, parameters.supports), (Some(20), Some(true)));
        assert_eq!(database.get_slicing_parameters(999).unwrap(), None);

        // El slicer no usa la orientación ni el material: no hay nada que volver a laminar.
        // Tampoco si el ajuste repite lo que ya pidió el solicitante.
        let not_for_slicer = UpdatedParameters {
            material: Some("PLA".to_string()),
            orientation: Some("acostada".to_string()),
            infill_percent: Some(20),
            ..UpdatedParameters::default()
        };
        assert!(database.update_print_parameters(request.id, &not_for_slicer).unwrap().is_empty());
        assert_eq!(slicing_status(&database, auto).0, "done");

        // Cambia el relleno: solo el G-code automático se vuelve a generar, con el ajuste.
        let more_infill = UpdatedParameters { infill_percent: Some(40), ..UpdatedParameters::default() };
        assert_eq!(database.update_print_parameters(request.id, &more_infill).unwrap(), vec![auto]);
        assert_eq!(slicing_status(&database, auto).0, "pending");
        assert_eq!(slicing_status(&database, operator).0, "done");
        assert_eq!(database.pending_stl_keys().unwrap(), vec![auto]);
        let parameters = database.get_slicing_parameters(request.id).unwrap().unwrap();
        assert_eq!((parameters.infill_percent, parameters.supports), (Some(40), Some(true)));
    }

    #[test]
    fn test_create_print_request_with_files_is_all_or_nothing() {
        let database = test_database();
        // Falla al guardar la segunda pieza: no tiene que quedar ni la solicitud ni los archivos.
        database
            .runtime
            .block_on(
                sqlx::query(
                    "CREATE TRIGGER fail_pieces BEFORE INSERT ON pieces WHEN NEW.piece_number = 2 \
                     BEGIN SELECT RAISE(ABORT, 'falla de prueba'); END",
                )
                .execute(&database.pool),
            )
            .unwrap();

        let files = [new_file("a.stl", b"solid a", 1), new_file("b.stl", b"solid b", 1)];
        assert!(
            database
                .create_print_request_with_files(&new_request(), &files)
                .is_err()
        );
        assert!(database.list_print_requests().unwrap().is_empty());
        assert!(database.pending_stl_keys().unwrap().is_empty());
    }

    #[test]
    fn test_list_keeps_files_and_pieces_with_their_request() {
        let database = test_database();
        let (first, _, _) = database
            .create_print_request_with_files(&new_request(), &[new_file("a.stl", b"solid a", 2)])
            .unwrap();
        let (second, _, _) = database
            .create_print_request_with_files(&new_request(), &[new_file("b.stl", b"solid b", 1)])
            .unwrap();
        let without_files = create_test_request(&database);

        let list = database.list_print_requests_with_files().unwrap();
        let summary: Vec<(i64, usize, usize)> = list
            .iter()
            .map(|(request, files, pieces)| (request.id, files.len(), pieces.len()))
            .collect();
        assert_eq!(
            summary,
            vec![(without_files.id, 0, 0), (second.id, 1, 1), (first.id, 1, 2)]
        );
    }

    #[test]
    fn test_save_stl_numbers_files_per_request() {
        let database = test_database();
        let first = create_test_request(&database);
        let second = create_test_request(&database);

        let one = database.save_stl(first.id, "uno.stl", b"solid uno").unwrap();
        let two = database.save_stl(first.id, "dos.stl", b"solid dos").unwrap();
        let other = database.save_stl(second.id, "otro.stl", b"solid x").unwrap();
        assert_eq!((one.file_number, two.file_number, other.file_number), (1, 2, 1));
        assert_eq!(two.print_request_id, first.id);
        assert_eq!(two.size_bytes, 9);
    }

    fn slicing_status(database: &Database, key: FileKey) -> (String, Option<String>) {
        database
            .runtime
            .block_on(
                sqlx::query_as(
                    "SELECT slicing_status, slicing_error FROM print_files \
                     WHERE print_request_id = ? AND file_number = ?",
                )
                .bind(key.print_request_id)
                .bind(key.file_number)
                .fetch_one(&database.pool),
            )
            .unwrap()
    }

    #[test]
    fn test_slicing_flow() {
        let database = test_database();
        let request = create_test_request(&database);
        let first = database.save_stl(request.id, "uno.stl", b"solid uno").unwrap().key();
        let second = database.save_stl(request.id, "dos.stl", b"solid dos").unwrap().key();

        assert_eq!(database.pending_stl_keys().unwrap(), vec![first, second]);
        assert_eq!(database.get_stl(first).unwrap(), Some(b"solid uno".to_vec()));
        assert_eq!(database.get_stl(key(request.id, 99)).unwrap(), None);

        database.save_gcode(first, "G1 X10").unwrap();
        database.save_slicing_error(second, "el slicer falló").unwrap();

        assert!(database.pending_stl_keys().unwrap().is_empty());
        assert_eq!(slicing_status(&database, first), ("done".to_string(), None));
        assert_eq!(
            slicing_status(&database, second),
            ("error".to_string(), Some("el slicer falló".to_string()))
        );
    }

    #[test]
    fn test_slicer_does_not_overwrite_operator_gcode() {
        let database = test_database();
        let request = create_test_request(&database);
        let file = database.save_stl(request.id, "pieza.stl", b"solid a").unwrap().key();
        database
            .runtime
            .block_on(
                sqlx::query(
                    "UPDATE print_files SET gcode = 'G1 operador', gcode_origin = 'operador' \
                     WHERE print_request_id = ? AND file_number = ?",
                )
                .bind(file.print_request_id)
                .bind(file.file_number)
                .execute(&database.pool),
            )
            .unwrap();

        database.save_gcode(file, "G1 slicer").unwrap();
        database.save_slicing_error(file, "falló").unwrap();
        assert_eq!(database.get_gcode(file).unwrap(), Some("G1 operador".to_string()));
    }

    #[test]
    fn test_get_file_and_gcode() {
        let database = test_database();
        let request = create_test_request(&database);

        assert_eq!(database.get_file(key(request.id, 1)).unwrap(), None);

        let saved = database.save_stl(request.id, "pieza.stl", b"solid a").unwrap();
        let file = database.get_file(saved.key()).unwrap().unwrap();
        assert_eq!(file, saved);
        assert_eq!(file.slicing_status, "pending");
        assert_eq!(database.get_gcode(saved.key()).unwrap(), None);

        database.save_gcode(saved.key(), "G1 X10").unwrap();
        assert_eq!(
            database.get_gcode(saved.key()).unwrap(),
            Some("G1 X10".to_string())
        );
    }
    #[test]
    fn test_create_empty_print_request_queues_recibida_notification() {
        let database = test_database();
        let created = database.create_empty_print_request(&new_request()).unwrap();

        assert_eq!(created.status, "pendiente");
        assert_eq!(
            database.notification_kinds(created.id).unwrap(),
            vec!["recibida"]
        );
        assert_eq!(
            database.list_print_requests_with_files().unwrap(),
            vec![(created, vec![], vec![])]
        );
    }

    #[test]
    fn test_incremental_blob_write_and_chunk_reads() {
        let database = test_database();
        let request = database.create_empty_print_request(&new_request()).unwrap();

        let mut original = vec![0x00; 80];
        original.extend((0..140_000u32).map(|i| (i % 251) as u8));
        let total_size = original.len() as u32;

        let (rowid, file_key) = database
            .create_empty_stl_file(request.id, "pieza.stl", total_size, 2)
            .unwrap();
        assert_eq!(file_key, key(request.id, 1));

        let c0 = &original[..65_536];
        let c1 = &original[65_536..131_072];
        let c2 = &original[131_072..];
        database.append_stl_chunk(rowid, 0, c0).unwrap();
        database.append_stl_chunk(rowid, 65_536, c1).unwrap();
        database.append_stl_chunk(rowid, 131_072, c2).unwrap();

        assert!(database.append_stl_chunk(rowid, total_size as u64, b"x").is_err());
        assert!(database.append_stl_chunk(999_999, 0, b"x").is_err());

        assert_eq!(database.mark_stl_ready(rowid).unwrap(), Some(file_key));
        assert_eq!(database.get_stl(file_key).unwrap().unwrap(), original);

        let (_, files, pieces) = &database.list_print_requests_with_files().unwrap()[0];
        assert_eq!(files.len(), 1);
        assert_eq!(pieces.len(), 2);

        let (dl_rowid, dl_name, dl_size) = database
            .get_transfer_download_info(file_key, false)
            .unwrap()
            .unwrap();
        assert_eq!((dl_rowid, dl_name.as_str(), dl_size), (rowid, "pieza.stl", total_size as i64));
        assert_eq!(
            database.get_transfer_chunk(dl_rowid, false, 65_536, c1.len()).unwrap(),
            c1
        );

        database.save_gcode(file_key, "G28\nG1 X10\n").unwrap();
        let (g_rowid, _, g_size) = database
            .get_transfer_download_info(file_key, true)
            .unwrap()
            .unwrap();
        assert_eq!(
            database.get_transfer_chunk(g_rowid, true, 0, g_size as usize).unwrap(),
            b"G28\nG1 X10\n"
        );
    }
}
