//! Crate de infraestrutura de armazenamento de mídia do Smart Core Assistant v2.
//!
//! Biblioteca interna **exclusiva** do app `apps/data_storage`: é a única que fala
//! o protocolo S3 (via `aws-sdk-s3`). O backend é o **Cloudflare R2**
//! (S3-compatible), configurado por variáveis `S3_*` em dev e em produção.
//!
//! A mídia é transitória no servidor: o binário vive no bucket por uma janela
//! curta; o que é permanente é o ponteiro + resumo/analise no Postgres. Esta crate
//! provê o `put/get/presign/delete` que sustenta esse modelo.

pub mod connection;
pub mod errors;
pub mod keys;
pub mod midia;

use aws_sdk_s3::presigning::PresigningConfig;
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::Client;
use std::time::Duration;
use uuid::Uuid;

pub use errors::StorageError;
pub use keys::{chave_midia, MediaType};
pub use midia::{CategoriaMidia, RecusaMidia};

/// Cliente de armazenamento de objetos S3-compatible (MinIO/R2).
#[derive(Clone)]
pub struct StorageClient {
    client: Client,
    bucket: String,
}

impl StorageClient {
    /// Cria o cliente a partir de um `Client` e bucket já resolvidos.
    pub fn new(client: Client, bucket: String) -> Self {
        Self { client, bucket }
    }

    /// Cria o cliente lendo a configuração do ambiente (`S3_*`).
    pub fn from_env() -> Result<Self, StorageError> {
        let (client, bucket) = connection::criar_cliente()?;
        Ok(Self { client, bucket })
    }

    /// Nome do bucket configurado.
    pub fn bucket(&self) -> &str {
        &self.bucket
    }

    /// Garante a existência do bucket (cria no MinIO; verifica no R2).
    pub async fn garantir_bucket(&self) -> Result<(), StorageError> {
        connection::garantir_bucket(&self.client, &self.bucket).await
    }

    /// Aplica a regra de lifecycle do bucket (N4.3 — defesa em profundidade da
    /// retenção). Best-effort: nunca falha o boot do serviço.
    pub async fn garantir_lifecycle(&self, expiration_days: i32) {
        connection::garantir_lifecycle(&self.client, &self.bucket, expiration_days).await
    }

    /// Aplica a política de CORS do bucket (N5.3 — paridade Web; mídia entregue
    /// por presign para origem cross-site). Best-effort: nunca falha o boot.
    pub async fn garantir_cors(&self, allowed_origins: &[String]) {
        connection::garantir_cors(&self.client, &self.bucket, allowed_origins).await
    }

    /// Confirma o acesso ao bucket (healthcheck).
    pub async fn health(&self) -> Result<(), StorageError> {
        connection::health(&self.client, &self.bucket).await
    }

    /// Monta a chave plana de um arquivo de um inquilino: `{tenant_id}/{file_name}`.
    fn chave(tenant_id: Uuid, file_name: &str) -> String {
        format!("{tenant_id}/{file_name}")
    }

    /// Envia (upload) os bytes de um arquivo do inquilino para o bucket.
    ///
    /// `content_type` (P2a): gravado como metadado do objeto. Sem ele o R2
    /// devolve `application/octet-stream` e o player/navegador não sabe o que
    /// fazer com o áudio ou a imagem lidos pela URL assinada.
    #[tracing::instrument(
        skip(self, data),
        fields(tenant_id = %tenant_id, file_name = %file_name, bytes = data.len()),
        err
    )]
    pub async fn put(
        &self,
        tenant_id: Uuid,
        file_name: &str,
        data: &[u8],
        content_type: Option<&str>,
    ) -> Result<String, StorageError> {
        let key = Self::chave(tenant_id, file_name);
        let mut req = self
            .client
            .put_object()
            .bucket(&self.bucket)
            .key(&key)
            .body(ByteStream::from(data.to_vec()));
        if let Some(ct) = content_type {
            req = req.content_type(ct);
        }
        req.send()
            .await
            .map_err(|e| StorageError::Upload(e.to_string()))?;

        tracing::info!("objeto enviado ao storage");
        Ok(self.uri(tenant_id, file_name))
    }

    /// URI do objeto, a mesma que o [`Self::put`] devolve (`s3://{bucket}/{chave}`).
    pub fn uri(&self, tenant_id: Uuid, file_name: &str) -> String {
        format!("s3://{}/{}", self.bucket, Self::chave(tenant_id, file_name))
    }

    /// Recupera os bytes de um arquivo do bucket.
    #[tracing::instrument(skip(self), fields(tenant_id = %tenant_id, file_name = %file_name), err)]
    pub async fn get(&self, tenant_id: Uuid, file_name: &str) -> Result<Vec<u8>, StorageError> {
        let key = Self::chave(tenant_id, file_name);
        let saida = self
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(&key)
            .send()
            .await
            .map_err(|e| {
                let svc = e.into_service_error();
                if svc.is_no_such_key() {
                    StorageError::NotFound
                } else {
                    StorageError::S3(svc.to_string())
                }
            })?;

        let bytes = saida
            .body
            .collect()
            .await
            .map_err(|e| StorageError::S3(e.to_string()))?
            .into_bytes()
            .to_vec();
        Ok(bytes)
    }

    /// N9/E1 — lê apenas os primeiros `n` bytes do objeto (via `Range`).
    ///
    /// Existe por causa da validação de mídia enviada pelo cliente: como o upload
    /// vai **direto** do navegador para o R2 (presign de PUT), o servidor nunca vê
    /// o binário. Sem isto, o mimetype declarado pelo cliente seria a única
    /// verdade — e um `.exe` renomeado para `.jpg` entraria na conversa.
    ///
    /// Baixar o arquivo inteiro só para ler a assinatura seria caro num vídeo de
    /// dezenas de MB; 32 bytes bastam para todos os formatos que aceitamos.
    #[tracing::instrument(skip(self), fields(tenant_id = %tenant_id, file_name = %file_name, n = n), err)]
    pub async fn primeiros_bytes(
        &self,
        tenant_id: Uuid,
        file_name: &str,
        n: usize,
    ) -> Result<Vec<u8>, StorageError> {
        let key = Self::chave(tenant_id, file_name);
        let saida = self
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(&key)
            // `Range` é inclusivo nas duas pontas no HTTP: 0-31 são 32 bytes.
            .range(format!("bytes=0-{}", n.saturating_sub(1)))
            .send()
            .await
            .map_err(|e| {
                let svc = e.into_service_error();
                if svc.is_no_such_key() {
                    StorageError::NotFound
                } else {
                    StorageError::S3(svc.to_string())
                }
            })?;

        Ok(saida
            .body
            .collect()
            .await
            .map_err(|e| StorageError::S3(e.to_string()))?
            .into_bytes()
            .to_vec())
    }

    /// Tamanho em bytes do objeto, ou `None` quando ele não existe (`HEAD`, sem
    /// baixar o corpo). Sustenta a contabilidade de `tenants_storage_usage`
    /// (N7.1): o `PutFile` só soma bytes quando a chave é nova (a mídia é
    /// content-addressable — o mesmo áudio reenviado sobrescreve a mesma chave e
    /// não deve ser contado duas vezes) e a purga só subtrai o que existia de fato.
    #[tracing::instrument(skip(self), fields(tenant_id = %tenant_id, file_name = %file_name), err)]
    pub async fn tamanho(
        &self,
        tenant_id: Uuid,
        file_name: &str,
    ) -> Result<Option<i64>, StorageError> {
        let key = Self::chave(tenant_id, file_name);
        match self
            .client
            .head_object()
            .bucket(&self.bucket)
            .key(&key)
            .send()
            .await
        {
            Ok(saida) => Ok(Some(saida.content_length().unwrap_or(0))),
            Err(e) => {
                let svc = e.into_service_error();
                if svc.is_not_found() {
                    Ok(None)
                } else {
                    Err(StorageError::S3(svc.to_string()))
                }
            }
        }
    }

    /// Gera uma URL pré-assinada (presigned GET) para download direto pelo cliente.
    ///
    /// `response_content_type` (P2a): vira `response-content-type` na query
    /// assinada, e o R2 responde com esse `Content-Type` — o player e o navegador
    /// decidem pelo cabeçalho da resposta, não pela extensão (a chave da mídia
    /// recebida nem tem extensão). Cobre também objetos antigos gravados sem
    /// `Content-Type`.
    ///
    /// **Nunca `ret` no `instrument`**: a URL devolvida é credencial de leitura
    /// do objeto até o TTL e não pode ir para span, log ou erro.
    #[tracing::instrument(
        skip(self, response_content_type),
        fields(tenant_id = %tenant_id, file_name = %file_name, ttl = ttl_segundos),
        err
    )]
    pub async fn presign(
        &self,
        tenant_id: Uuid,
        file_name: &str,
        ttl_segundos: u64,
        response_content_type: Option<&str>,
    ) -> Result<String, StorageError> {
        let key = Self::chave(tenant_id, file_name);
        let cfg = PresigningConfig::expires_in(Duration::from_secs(ttl_segundos))
            .map_err(|e| StorageError::ConfigError(e.to_string()))?;
        let mut req = self.client.get_object().bucket(&self.bucket).key(&key);
        if let Some(ct) = response_content_type {
            req = req.response_content_type(ct);
        }
        let assinada = req
            .presigned(cfg)
            .await
            .map_err(|e| StorageError::S3(e.to_string()))?;
        Ok(assinada.uri().to_string())
    }

    /// N9/E1 — URL pré-assinada de **PUT**, para o cliente subir o binário direto
    /// ao R2 sem passar pelo gRPC-Web.
    ///
    /// Existe separada de [`Self::presign`] (que assina GET) porque a assinatura
    /// cobre o método HTTP: uma URL de GET não aceita PUT.
    ///
    /// **`content_type` faz parte da assinatura.** O R2 recusa o upload se o
    /// header `Content-Type` do PUT divergir do que foi assinado — o cliente
    /// precisa mandar exatamente este valor. Assinar sem `Content-Type` também
    /// não serve: o objeto chegaria como `application/octet-stream` e o browser
    /// baixaria a imagem em vez de exibi-la.
    ///
    /// A URL devolvida é **credencial temporária**: quem a tiver escreve no
    /// bucket até o TTL. Nunca pode ir para log, span, métrica ou mensagem de
    /// erro (ver `08_diretrizes_seguranca.md` §4.1).
    #[tracing::instrument(
        skip(self),
        fields(tenant_id = %tenant_id, file_name = %file_name, ttl = ttl_segundos),
        err
    )]
    pub async fn presign_put(
        &self,
        tenant_id: Uuid,
        file_name: &str,
        content_type: &str,
        ttl_segundos: u64,
    ) -> Result<String, StorageError> {
        let key = Self::chave(tenant_id, file_name);
        let cfg = PresigningConfig::expires_in(Duration::from_secs(ttl_segundos))
            .map_err(|e| StorageError::ConfigError(e.to_string()))?;
        let req = self
            .client
            .put_object()
            .bucket(&self.bucket)
            .key(&key)
            .content_type(content_type)
            .presigned(cfg)
            .await
            .map_err(|e| StorageError::S3(e.to_string()))?;
        Ok(req.uri().to_string())
    }

    /// Copia um objeto do inquilino para outra chave do **mesmo** inquilino, sem
    /// baixar o conteúdo. O `Content-Type` acompanha a cópia (diretiva `COPY`, o
    /// padrão do S3). Repetir com o mesmo destino é seguro: sobrescreve.
    #[tracing::instrument(skip_all, fields(tenant_id = %tenant_id), err)]
    pub async fn copiar(
        &self,
        tenant_id: Uuid,
        origem: &str,
        destino: &str,
    ) -> Result<(), StorageError> {
        // `x-amz-copy-source` viaja num cabeçalho e o S3 exige o valor codificado.
        let copy_source = codificar_caminho(&format!(
            "{}/{}",
            self.bucket,
            Self::chave(tenant_id, origem)
        ));
        self.client
            .copy_object()
            .bucket(&self.bucket)
            .key(Self::chave(tenant_id, destino))
            .copy_source(copy_source)
            .send()
            .await
            .map_err(|e| {
                // `CopyObject` não modela `NoSuchKey`; o que sobra é o código cru.
                let svc = e.into_service_error();
                if svc.meta().code() == Some("NoSuchKey") {
                    StorageError::NotFound
                } else {
                    StorageError::S3(svc.to_string())
                }
            })?;
        Ok(())
    }

    /// Remove fisicamente um objeto do bucket. Idempotente (o S3 não falha se ausente).
    #[tracing::instrument(skip(self), fields(tenant_id = %tenant_id, file_name = %file_name), err)]
    pub async fn delete(&self, tenant_id: Uuid, file_name: &str) -> Result<(), StorageError> {
        let key = Self::chave(tenant_id, file_name);
        self.client
            .delete_object()
            .bucket(&self.bucket)
            .key(&key)
            .send()
            .await
            .map_err(|e| StorageError::S3(e.to_string()))?;
        tracing::info!("objeto removido do storage");
        Ok(())
    }
}

/// Percent-encoding de um caminho `bucket/chave`, preservando as barras.
fn codificar_caminho(caminho: &str) -> String {
    let mut saida = String::with_capacity(caminho.len());
    for b in caminho.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
            saida.push(b as char);
        } else {
            saida.push_str(&format!("%{b:02X}"));
        }
    }
    saida
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn cliente(endpoint: String) -> StorageClient {
        let cfg = connection::S3Config {
            endpoint,
            region: "auto".to_string(),
            access_key_id: "chave".to_string(),
            secret_access_key: "segredo".to_string().into(),
            bucket: "balde".to_string(),
            force_path_style: true,
        };
        StorageClient::new(
            connection::criar_cliente_com_config(&cfg),
            cfg.bucket.clone(),
        )
    }

    #[test]
    fn codifica_o_que_nao_cabe_num_cabecalho_e_preserva_a_barra() {
        assert_eq!(
            codificar_caminho("balde/t/media/a b+ç%.jpg"),
            "balde/t/media/a%20b%2B%C3%A7%25.jpg"
        );
    }

    #[tokio::test]
    async fn copiar_pede_a_copia_dentro_do_prefixo_do_tenant() {
        let s3 = MockServer::start().await;
        let tenant = Uuid::from_u128(7);
        Mock::given(method("PUT"))
            .and(path(format!("/balde/{tenant}/outbound/2/b")))
            .and(header(
                "x-amz-copy-source",
                format!("balde/{tenant}/media/1/a%20b").as_str(),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
                 <CopyObjectResult><ETag>&quot;x&quot;</ETag></CopyObjectResult>",
            ))
            .expect(1)
            .mount(&s3)
            .await;

        cliente(s3.uri())
            .copiar(tenant, "media/1/a b", "outbound/2/b")
            .await
            .expect("a cópia deve dar certo");
    }

    #[tokio::test]
    async fn copiar_origem_ausente_e_not_found() {
        let s3 = MockServer::start().await;
        Mock::given(method("PUT"))
            .respond_with(ResponseTemplate::new(404).set_body_string(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
                 <Error><Code>NoSuchKey</Code><Message>ausente</Message></Error>",
            ))
            .mount(&s3)
            .await;

        let r = cliente(s3.uri())
            .copiar(Uuid::nil(), "media/1/a", "outbound/2/b")
            .await;
        assert!(matches!(r, Err(StorageError::NotFound)), "veio {r:?}");
    }
}
