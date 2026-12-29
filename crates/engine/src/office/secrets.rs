//! The certificate of the main PC, the secrets of the office PCs, and the TLS settings of both sides. Everything here
//! comes from rustls, ring and rcgen; nothing of it is own cryptography (standard 10.5).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use domain::office::FingerprintStart;
use rand::Rng;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::version::TLS13;
use rustls::{CertificateError, ClientConfig, DigitallySignedStruct, ServerConfig, SignatureScheme};

use crate::platform::config::Secret;

/// A SHA-256.
pub(super) type Hash = [u8; 32];

pub(super) fn sha256(bytes: &[u8]) -> Hash {
    let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
    let mut hash = [0; 32];
    hash.copy_from_slice(digest.as_ref());
    hash
}

pub(super) fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    rand::rng().fill_bytes(&mut bytes);
    bytes
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(super) fn unhex(text: &str) -> Option<Vec<u8>> {
    let digits = text.as_bytes();
    if !digits.len().is_multiple_of(2) || !digits.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok()).collect()
}

pub(super) fn start_of(fingerprint: &Hash) -> FingerprintStart {
    let mut start = [0; 10];
    start.copy_from_slice(&fingerprint[..10]);
    start
}

/// ring stays the provider for the reason in [`crate::platform::tls`].
fn provider() -> Arc<CryptoProvider> {
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    Arc::new(provider)
}

/// A new certificate and its private key, the key as text for the key store. The name in it is neutral: office PCs know
/// the certificate itself, so nobody reads the name.
pub(super) fn new_certificate() -> Result<(Vec<u8>, Secret), rcgen::Error> {
    let key = rcgen::KeyPair::generate()?;
    let certificate = rcgen::CertificateParams::new(vec!["main-pc".to_owned()])?.self_signed(&key)?;
    Ok((certificate.der().to_vec(), Secret::new(hex(&key.serialize_der()))))
}

/// The server's side: TLS 1.3 only (rule 6). An error when the key is not the one of the certificate.
pub(super) fn server(certificate: &[u8], key: &Secret) -> Result<Arc<ServerConfig>, rustls::Error> {
    let key = unhex(key.expose()).ok_or_else(|| rustls::Error::General("the key cannot be read".into()))?;
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key));
    let config = ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&TLS13])?
        .with_no_client_auth()
        .with_single_cert(vec![CertificateDer::from(certificate.to_vec())], key)?;
    Ok(Arc::new(config))
}

/// Which certificate an office PC takes for its main PC (rules 7 and 10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Expected {
    /// The one it was connected to.
    Whole(Hash),
    /// The first bytes, from a connection code.
    Start(FingerprintStart),
}

/// Takes the one expected certificate and no other. No authority is asked, so none can be tricked.
#[derive(Debug)]
pub(super) struct OneCertificate {
    expected: Expected,
    provider: Arc<CryptoProvider>,
    /// The fingerprint of the certificate that was taken.
    pub seen: OnceLock<Hash>,
    /// Another one was shown since this was last set to false.
    pub has_refused: AtomicBool,
}

impl ServerCertVerifier for OneCertificate {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let fingerprint = sha256(certificate);
        let is_expected = match self.expected {
            Expected::Whole(whole) => fingerprint == whole,
            Expected::Start(start) => start_of(&fingerprint) == start,
        };
        if !is_expected {
            self.has_refused.store(true, Ordering::Relaxed);
            return Err(rustls::Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure));
        }
        let _ = self.seen.set(fingerprint);
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _certificate: &CertificateDer<'_>,
        _signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("only TLS 1.3 is spoken here".into()))
    }

    /// That the other side holds the private key, not only the certificate, which is no secret.
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        rustls::crypto::verify_tls13_signature(message, certificate, signature, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// The office PC's side.
pub(super) fn client(expected: Expected) -> Result<(ClientConfig, Arc<OneCertificate>), rustls::Error> {
    let provider = provider();
    let one = OneCertificate {
        expected,
        provider: Arc::clone(&provider),
        seen: OnceLock::new(),
        has_refused: AtomicBool::new(false),
    };
    let one = Arc::new(one);
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(Arc::clone(&one) as Arc<dyn ServerCertVerifier>)
        .with_no_client_auth();
    // The name of the main PC is of no use there, and nobody who listens has to read it.
    config.enable_sni = false;
    Ok((config, one))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_read_back_from_their_text() {
        let bytes: [u8; 32] = random();
        assert_eq!(unhex(&hex(&bytes)).unwrap(), bytes);
        assert_eq!(hex(&sha256(b"abc"))[..16], *"ba7816bf8f01cfea");
        for wrong in ["a", "zz", "é1"] {
            assert_eq!(unhex(wrong), None);
        }
    }

    #[test]
    fn a_key_opens_only_its_own_certificate() {
        let ((certificate, key), (_, other)) = (new_certificate().unwrap(), new_certificate().unwrap());
        assert!(server(&certificate, &key).is_ok());
        assert!(server(&certificate, &other).is_err());
        assert!(server(&certificate, &Secret::new("not a key")).is_err());
        assert!(key.expose().len() < 2560, "it fits into the key store of Windows");
    }
}
