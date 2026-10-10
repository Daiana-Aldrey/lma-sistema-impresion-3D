

//Como no usamos librerías HTTP externas, devolvemos el texto que cumple con el estándar de red HTTP/1.1

pub fn handle_health_check_request(raw_request: &str) -> String {
    let first_line = raw_request.lines().next().unwrap_or("");

    if first_line.starts_with("GET /api/v1/health") {
        let response_body = "Additive Manufacturing Laboratory (LMA) System - Operational\n";
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{}",
            response_body.len(),
            response_body
        )
    } else {
        let response_body = "Resource Not Found";
        format!(
            "HTTP/1.1 404 NOT FOUND\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{}",
            response_body.len(),
            response_body
        )
    }
}


#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_healt_check_ok() {
        let req = "GET /api/v1/health HTTP/1.1\r\nHost: localhost\r\n\r\n";
        let res =handle_health_check_request(req);

        assert!(res.starts_with("HTTP/1.1 200 OK"));
        assert!(res.contains("Additive Manufacturing Laboratory (LMA) System - Operational"));
    }

     #[test]
    fn test_healt_check_not_found() {
        let req = "GET /api/v1/invalid HTTP/1.1\r\nHost: localhost\r\n\r\n";
        let res =handle_health_check_request(req);

        assert!(res.starts_with("HTTP/1.1 404 NOT FOUND"));
        assert!(res.contains("Resource Not Found"));
    }

}
