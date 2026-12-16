#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FileBlob {
    pub rel_path: String,
    pub bytes: Vec<u8>,
    pub mtime_unix: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMeta {
    pub rel_path: String,
    pub sha1_hex: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FarmSnapshot {
    pub farm_id: String,
    pub files: Vec<FileMeta>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Side {
    Cloud,
    Phone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Resolution {
    KeepCloud,
    KeepPhone,
}
