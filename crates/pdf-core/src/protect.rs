//! Password-protected copies, and copies without a password.

use crate::{Error, MAX_INPUT_BYTES, PdfDocument, Result, save};
use lopdf::encryption::crypt_filters::{Aes256CryptFilter, CryptFilter};
use lopdf::{Document, EncryptionState, EncryptionVersion, Object, Permissions, StringFormat};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Longest password a PDF of this kind can hold, in UTF-8 bytes.
pub const MAX_PROTECTION_PASSWORD_BYTES: usize = 127;

/// How a copy is protected. Readers decide whether they respect the permissions.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Protection {
    /// Asked when the file is opened. May be empty when `owner_password` is not.
    pub open_password: String,
    /// Gives every right. When empty, the opening password does.
    pub owner_password: String,
    pub allow_printing: bool,
    pub allow_copying: bool,
    pub allow_changes: bool,
}

impl std::fmt::Debug for Protection {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Protection")
            .field("allow_printing", &self.allow_printing)
            .field("allow_copying", &self.allow_copying)
            .field("allow_changes", &self.allow_changes)
            .finish_non_exhaustive()
    }
}

impl Protection {
    /// Everything a dialog can check before any work starts.
    pub fn validate(&self) -> Result<()> {
        if self.open_password.is_empty() && self.owner_password.is_empty() {
            return Err(Error::Invalid("a password is needed"));
        }
        if [&self.open_password, &self.owner_password]
            .iter()
            .any(|password| password.len() > MAX_PROTECTION_PASSWORD_BYTES)
        {
            return Err(Error::Limit("a password can hold 127 bytes"));
        }
        let restricted = !(self.allow_printing && self.allow_copying && self.allow_changes);
        if restricted
            && (self.owner_password.is_empty() || self.owner_password == self.open_password)
        {
            return Err(Error::Invalid(
                "restrictions need a second password, different from the first",
            ));
        }
        Ok(())
    }

    fn permissions(&self) -> Permissions {
        let mut permissions = Permissions::COPYABLE_FOR_ACCESSIBILITY;
        if self.allow_printing {
            permissions |= Permissions::PRINTABLE | Permissions::PRINTABLE_IN_HIGH_QUALITY;
        }
        if self.allow_copying {
            permissions |= Permissions::COPYABLE;
        }
        if self.allow_changes {
            permissions |= Permissions::MODIFIABLE
                | Permissions::ANNOTABLE
                | Permissions::FILLABLE
                | Permissions::ASSEMBLABLE;
        }
        permissions
    }
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes)
        .map_err(|_| Error::Refused("this system has no secure random numbers"))?;
    Ok(bytes)
}

impl PdfDocument {
    /// The document encrypted with AES-256, opened again with each password and compared.
    pub fn protected_bytes(&self, protection: &Protection) -> Result<Vec<u8>> {
        self.ensure_editable()?;
        protection.validate()?;
        let mut document = self.document.clone();
        if !matches!(document.version.as_str(), "1.7" | "2.0") {
            document.version = "1.7".into();
        }
        if document.trailer.get(b"ID").is_err() {
            let id = Object::String(random::<16>()?.to_vec(), StringFormat::Hexadecimal);
            document.trailer.set("ID", vec![id.clone(), id]);
        }
        let key = random::<32>()?;
        let owner = if protection.owner_password.is_empty() {
            &protection.open_password
        } else {
            &protection.owner_password
        };
        let filter: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
        let state = EncryptionState::try_from(EncryptionVersion::V5 {
            encrypt_metadata: true,
            crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), filter)]),
            file_encryption_key: &key,
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: owner,
            user_password: &protection.open_password,
            permissions: protection.permissions(),
        })
        .map_err(|_| Error::Refused("this password holds characters a PDF cannot use"))?;
        let expected = document.clone();
        document.encrypt(&state)?;
        // Optional here, but some readers assume a short key without it.
        let lock = document.trailer.get(b"Encrypt")?.as_reference()?;
        let lock = document.get_object_mut(lock)?.as_dict_mut()?;
        lock.set("Length", 256);
        let filter = lock.get_mut(b"CF")?.as_dict_mut()?;
        let filter = filter.get_mut(b"StdCF")?.as_dict_mut()?;
        filter.set("AuthEvent", "DocOpen");
        filter.set("Length", 32);
        let bytes = save::serialize_bounded(&document, MAX_INPUT_BYTES)?;
        drop(document);
        for password in [owner, &protection.open_password] {
            let reopened = Self::load(&bytes, Some(password))?;
            if !reopened.encrypted_input || reopened.pages != self.pages {
                return Err(Error::Verification("the protected copy changed the pages"));
            }
            save::verify_objects(&expected, &reopened.document)?;
        }
        if !protection.open_password.is_empty()
            && !matches!(Self::load(&bytes, Some("")), Err(error) if error.is_invalid_password())
        {
            return Err(Error::Verification(
                "the protected copy opens without a password",
            ));
        }
        Ok(bytes)
    }

    /// An ordinary copy of a protected document. `password` is the one that opened it:
    /// when the author limited what readers may do, only the owner password is enough.
    pub fn unprotected(&self, password: &str) -> Result<Self> {
        if !self.encrypted_input {
            return Err(Error::Refused("this document has no password"));
        }
        let state = self
            .document
            .encryption_state
            .as_ref()
            .ok_or(Error::Refused("this kind of protection is not supported"))?;
        let everything = Permissions::MODIFIABLE | Permissions::COPYABLE;
        if !state.permissions().contains(everything) {
            let mut lock = Document::new();
            if let Ok(id) = self.document.trailer.get(b"ID") {
                lock.trailer
                    .set("ID", self.document.dereference(id)?.1.clone());
            }
            let id = lock.add_object(state.encode().map_err(lopdf::Error::from)?);
            lock.trailer.set("Encrypt", id);
            if lock.authenticate_owner_password(password).is_err() {
                return Err(Error::Refused(
                    "the author limited this file; open it with the owner password to remove that",
                ));
            }
        }
        let mut document = self.document.clone();
        document.encryption_state = None;
        document.trailer.remove(b"Encrypt");
        let bytes = save::serialize_bounded(&document, MAX_INPUT_BYTES)?;
        let copy = Self::load(&bytes, None)?;
        if copy.encrypted_input || copy.pages != self.pages {
            return Err(Error::Verification("the unlocked copy changed the pages"));
        }
        save::verify_objects(&document, &copy.document)?;
        copy.ensure_editable()?;
        Ok(copy)
    }
}
