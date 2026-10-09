use std::net;

pub struct Server{
    address: String,
}

impl Server {

    // creates new server
    pub fn new(address: &str) -> Self {
        Self {
            address: address.to_string(),
        }
    }

    // si vamos a usar TCP se puede hardcodear el puerto para que sea el 80 
    // y tener una lista de puertos por si falla...

    pub fn listen<F>(&self, mut callback: F) -> std::io::Result<()>
    where 
        F: FnMut(String) -> String,
    {
        let listener = TcpListener::bind(&self.address)?;

        for stream in listener.incoming() {
            handle_stream(&mut stream?, &mut callback);
        }
        Ok(())
    }

    // acá estoy como pasando una función por puntero que funciona como callback
    // para que quien use la función, pase las instrucciones de qué hacer cuando se 
    // establece la conexión
    
    fn handle_stream<F>(&self, stream: &mut TcpStream, callback: &mut F) -> std::io::Result<()>
    where 
        F: FnMut(String) -> String,
    {
        
            let mut buffer = [0; 2048];
            let bytes_read = stream.read(&mut buffer);

            if !bytes_read {
                return Ok(());
            }

            let req = String::from_utf8_lossy(&buffer[..bytes_read]).to_string();
            let res = callback(req);

            stream.write_all(response_payload.as_bytes())?;
            stream.flush()?;
            Ok(())
    }

    
}