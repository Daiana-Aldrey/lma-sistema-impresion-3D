// Seria algo que se base en esto
/*
let data: Vec<u8> = database.get_stl(key)?.unwrap();
let offset = sqn as usize * FILE_SEGMENT_BYTES;
if offset >= data.len() {
return Err(ApplicationError::NotFound(...));
}
let end = (offset + FILE_SEGMENT_BYTES).min(data.len());
let segment = FileHandler {
sqn,
description: transfer_id.to_string(),
file: data[offset..end].to_vec(),


Upload
let handler = FileHandler::from_bytes(&request.body)?;
if handler.description != transfer_id { return Err(BadRequest); }

}; */