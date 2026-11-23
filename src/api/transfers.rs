use std::sync::mpsc::Sender;

use crate::db::Database;
use crate::protocol::{InitialHeader, TransferRegistry};
use crate::server::http::{Request, parse_form};
use crate::slicer::stl_file::{FileKey, gcode_file_name, stl_download_name};
use crate::utils::error::ApplicationError;

pub const TRANSFERS_PREFIX: &str = "/api/v1/transfers/";

/// POST /api/v1/transfers/upload
/// Body/Query: `print_request_id`, `name`, `total_size`, y opcional `copies` (default 1).
pub fn start_upload(
    request: &Request,
    database: &Database,
    transfers: &TransferRegistry,
) -> Result<Vec<u8>, ApplicationError> {
    let req_id = parse_i64_param(request, "print_request_id")?;
    let copies = parse_optional_u32_param(request, "copies")?.unwrap_or(1).max(1);

    Ok(transfers.start_upload(request, |header| {
        let (rowid, _) =
            database.create_empty_stl_file(req_id, &header.name, header.total_size, copies)?;
        Ok(rowid)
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
    let mut finished_rowid = None;

    let response = transfers.handle_upload_segment(request, token, |rowid, offset, chunk| {
        finished_rowid = Some(rowid);
        database.append_stl_chunk(rowid, offset, chunk)
    });

    if let Some(rowid) = finished_rowid
        && std::str::from_utf8(&response)
        .unwrap_or("")
        .contains("\"finished\":true")
        && let Some(key) = database.mark_stl_ready(rowid)?
    {
        let _ = slicer_queue.send(key);
    }

    Ok(response)
}

/// POST /api/v1/transfers/download
/// Body/Query: `print_request_id`, `file_number`, y opcional `kind` ("stl" | "gcode", default "stl").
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
    let kind = parse_optional_str_param(request, "kind").unwrap_or_else(|| "stl".to_string());
    let is_gcode = match kind.as_str() {
        "stl" => false,
        "gcode" => true,
        _ => return Err(ApplicationError::BadRequest("kind debe ser 'stl' o 'gcode'".into())),
    };

    let (rowid, raw_name, size_bytes) = database
        .get_transfer_download_info(key, is_gcode)?
        .ok_or_else(|| ApplicationError::NotFound("archivo".into()))?;
    let total_size = u32::try_from(size_bytes)
        .map_err(|_| ApplicationError::BadRequest("archivo > 4GB".into()))?;

    let download_name = if is_gcode {
        gcode_file_name(&raw_name)
    } else {
        stl_download_name(&raw_name)
    };

    let encoded_id = (rowid << 1) | i64::from(is_gcode);
    let header = InitialHeader::new(download_name, String::new(), total_size, token)
        .map_err(ApplicationError::BadRequest)?;
    Ok(transfers.start_download(encoded_id, &header))
}

/// POST /api/v1/transfers/download/next
/// Body: `transfer_id`
pub fn download_next(
    request: &Request,
    database: &Database,
    transfers: &TransferRegistry,
) -> Result<Vec<u8>, ApplicationError> {
    let token = request.cookie("lma_session").unwrap_or("");
    let transfer_id = parse_required_str_param(request, "transfer_id")?;

    Ok(
        transfers.handle_download_segment(&transfer_id, token, |encoded_id, offset, len| {
            let rowid = encoded_id >> 1;
            let is_gcode = (encoded_id & 1) == 1;
            database.get_transfer_chunk(rowid, is_gcode, offset, len)
        }),
    )
}

fn parse_optional_str_param(request: &Request, key: &str) -> Option<String> {
    std::str::from_utf8(&request.body)
        .ok()
        .and_then(|text| parse_form(text).get(key).cloned())
        .or_else(|| parse_form(&request.query).get(key).cloned())
}

fn parse_required_str_param(request: &Request, key: &str) -> Result<String, ApplicationError> {
    parse_optional_str_param(request, key)
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| ApplicationError::BadRequest(format!("falta {}", key)))
}

fn parse_i64_param(request: &Request, key: &str) -> Result<i64, ApplicationError> {
    let raw = parse_required_str_param(request, key)?;
    raw.parse::<i64>()
        .map_err(|_| ApplicationError::BadRequest(format!("{} inválido: '{}'", key, raw)))
}

fn parse_optional_u32_param(request: &Request, key: &str) -> Result<Option<u32>, ApplicationError> {
    match parse_optional_str_param(request, key) {
        Some(raw) => raw
            .parse::<u32>()
            .map(Some)
            .map_err(|_| ApplicationError::BadRequest(format!("{} inválido: '{}'", key, raw))),
        None => Ok(None),
    }
}