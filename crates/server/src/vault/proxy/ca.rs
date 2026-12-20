//! The proxy's certificate authority, made fresh each time the server
//! starts, and the certificates it issues for the hosts it reads into.
//! Only commands given its bundle trust it, and its key never leaves memory.

use anyhow::{Context, Result};
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, IsCa, Issuer, KeyPair,
    KeyUsagePurpose,
};
use rustls::{
    ServerConfig,
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
};
use std::{collections::HashMap, sync::Arc};

pub(super) struct Ca {
    issuer: Issuer<'static, KeyPair>,
    der: CertificateDer<'static>,
    pem: String,
    /// The TLS setup for each host it issued a certificate for.
    issued: std::sync::Mutex<HashMap<String, Arc<ServerConfig>>>,
}

impl Ca {
    pub(super) fn new() -> Result<Self> {
        let mut params = CertificateParams::default();
        let mut name = DistinguishedName::new();
        name.push(DnType::CommonName, "Thingy secrets proxy");
        name.push(DnType::OrganizationName, "Thingy");
        params.distinguished_name = name;
        params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];

        let key = KeyPair::generate().context("making the proxy's CA key")?;
        let cert = params
            .self_signed(&key)
            .context("making the proxy's CA certificate")?;

        Ok(Self {
            der: cert.der().clone(),
            pem: cert.pem(),
            issuer: Issuer::new(params, key),
            issued: Default::default(),
        })
    }

    /// The CA's certificate, PEM encoded.
    pub(super) fn pem(&self) -> &str {
        &self.pem
    }

    /// The TLS setup that answers as `host`, with a certificate issued for it.
    pub(super) fn server_config(&self, host: &str) -> Result<Arc<ServerConfig>> {
        if let Some(config) = crate::lock(&self.issued).get(host) {
            return Ok(config.clone());
        }

        let mut params =
            CertificateParams::new(vec![host.to_owned()]).context("a certificate for the host")?;
        // Python 3.13 and later refuse a certificate without it.
        params.use_authority_key_identifier_extension = true;
        let key = KeyPair::generate().context("making a host key")?;
        let cert = params
            .signed_by(&key, &self.issuer)
            .context("issuing a host certificate")?;
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
        let mut config = ServerConfig::builder_with_provider(super::provider())
            .with_safe_default_protocol_versions()
            .context("the proxy's TLS versions")?
            .with_no_client_auth()
            .with_single_cert(vec![cert.der().clone(), self.der.clone()], key)
            .context("the proxy's host certificate")?;
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        let config = Arc::new(config);

        crate::lock(&self.issued).insert(host.to_owned(), config.clone());
        Ok(config)
    }
}
