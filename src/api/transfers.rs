use std::sync::mpsc::Sender;

use crate::db::Database;
use crate::protocol::{InitialHeader, TransferRegistry};
use crate::server::http::{Request, parse_form};
use crate::slicer::stl_file::FileKey;
use crate::utils::error::ApplicationError;

pub const TRANSFERS_PREFIX: &str = "/api/v1/transfers/";

/// POST /api/v1/transfers/upload
pub fn start_upload(
    request: &Request,
    database: &Database,
    transfers: &TransferRegistry,
) -> Result<Vec<u8>, ApplicationError> {
    let req_id = parse_i64_param(request, "print_request_id")?;
    Ok(transfers.start_upload(request, |header| {
        database.begin_stl_upload(req_id, &header.name)
    }))
}

/// POST /api/v1/transfers/upload/chunk
pub fn upload_chunk(
    request: &Request,
    database: &Database,
    slicer_queue: &Sender<FileKey>,
    transfers: &TransferRegistry,
) -> Result<Vec<u8>, ApplicationError> {
    let token = request.cookie("lma_session").unwrap_or("public");
    let mut uploaded_file_id = None;

    let response = transfers.handle_upload_segment(request, token, |db_file_id, offset, chunk| {
        uploaded_file_id = Some(db_file_id);
        database.append_stl_chunk(db_file_id, offset, chunk)
    });

    if let Some(db_file_id) = uploaded_file_id
        && std::str::from_utf8(&response)
        .unwrap_or("")
        .contains("\"finished\":true")
    {
        let key = database.finalize_stl_upload(db_file_id)?;
        let _ = slicer_queue.send(key);
    }

    Ok(response)
}

/// POST /api/v1/transfers/download
pub fn start_download(
    request: &Request,
    database: &Database,
    transfers: &TransferRegistry,
) -> Result<Vec<u8>, ApplicationError> {
    let token = request
        .cookie("lma_session")
        .ok_or_else(|| ApplicationError::Unauthorized("Missing session_token".into()))?
        .to_string();

    let key = FileKey {
        print_request_id: parse_i64_param(request, "print_request_id")?,
        file_number: parse_i64_param(request, "file_number")?,
    };

    let (db_file_id, file_name, size_bytes) = database
        .get_stl_download_info(key)?
        .ok_or_else(|| ApplicationError::NotFound("archivo".into()))?;
    let total_size = u32::try_from(size_bytes)
        .map_err(|_| ApplicationError::BadRequest("archivo > 4GB".into()))?;
    let header = InitialHeader::new(file_name, String::new(), total_size, token)
        .map_err(ApplicationError::BadRequest)?;
    Ok(transfers.start_download(db_file_id, &header))
}

/// GET /api/v1/transfers/{transfer_id}/next
pub fn download_next(
    request: &Request,
    database: &Database,
    transfers: &TransferRegistry,
) -> Result<Vec<u8>, ApplicationError> {
    let token = request.cookie("lma_session").unwrap_or("");
    let transfer_id = parse_transfer_id_next(&request.path)?;
    Ok(
        transfers.handle_download_segment(transfer_id, token, |db_file_id, offset, len| {
            database.get_stl_chunk(db_file_id, offset, len)
        }),
    )
}

fn parse_i64_param(request: &Request, key: &str) -> Result<i64, ApplicationError> {
    let raw = std::str::from_utf8(&request.body)
        .ok()
        .and_then(|text| parse_form(text).get(key).cloned())
        .or_else(|| parse_form(&request.query).get(key).cloned())
        .ok_or_else(|| ApplicationError::BadRequest(format!("falta {}", key)))?;

    raw.parse::<i64>()
        .map_err(|_| ApplicationError::BadRequest(format!("{} inválido: '{}'", key, raw)))
}

fn parse_transfer_id_next(path: &str) -> Result<&str, ApplicationError> {
    path.strip_prefix(TRANSFERS_PREFIX)
        .and_then(|s| s.strip_suffix("/next"))
        .filter(|id| !id.is_empty())
        .ok_or_else(|| ApplicationError::BadRequest("ruta de descarga inválida".into()))
}