#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum PrinterStatus {
    Available,              
    Busy,                   
    AwaitingConfirmation, 
    Maintenance,           
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
pub enum Priority {
    External,               
    Uba,                 
    Fiuba,                    
}

impl Priority {
    pub fn from_email(email: &str) -> Self {
        if let Some((_, domain)) = email.rsplit_once('@') {
            match domain {
                "fi.uba.ar" | "fiuba" => Priority::Fiuba,
                "uba.ar" => Priority::Uba,
                _ => Priority::External,
            }
        } else {
            Priority::External
        }
    }
}

#[allow(dead_code)]
pub enum OperatorResponse {
    Finished,                            
    NeedsMoreTime { extra_minutes: u32 }, 
    Failed,                              
}