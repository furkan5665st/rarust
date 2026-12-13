pub mod compress;
pub mod crypto;
pub mod error;
pub mod modify;
pub mod recovery_record;
pub mod rev;
pub mod vint;
pub mod writer;

pub use compress::{CompressionMethod, Rar5LzEncoder};
pub use error::{Rar5Error, Result};
pub use modify::{
    Rar5ArchiveMetadata, Rar5UpdateMode, add_recovery_record, delete_entries, inspect_rar5,
    lock_archive, rename_entry, set_comment, set_sfx_stub, update_entries,
};
pub use recovery_record::{RepairReport, repair_rar5_archive};
pub use rev::{create_recovery_volumes, reconstruct_volumes};
pub use vint::RAR5_SIGNATURE;
pub use writer::{
    Rar5InputEntry, Rar5Redirection, Rar5WriteOptions, Rar5WriteResult, RedirectionKind,
    write_rar5_archive,
};
