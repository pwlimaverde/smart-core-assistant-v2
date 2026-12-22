use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::{errors::DbError, security::RequestContext};

#[derive(Clone, sqlx::FromRow, serde::Serialize, serde::Deserialize)]
pub struct Cliente {
    pub id: i32,
    pub tenant_id: Uuid,
    pub nome_fantasia: String,
    pub slug: String,
    pub razao_social: Option<String>,
    pub tipo: Option<String>,
    pub cnpj: Option<String>,
    pub cpf: Option<String>,
    pub telefone: Option<String>,
    pub site: Option<String>,
    pub ramo_atividade: Option<String>,
    pub observacoes: Option<String>,
    pub cargo_responsavel: Option<String>,
    pub cep: Option<String>,
    pub logradouro: Option<String>,
    pub numero: Option<String>,
    pub complemento: Option<String>,
    pub bairro: Option<String>,
    pub cidade: Option<String>,
    pub uf: Option<String>,
    pub pais: Option<String>,
    pub data_cadastro: DateTime<Utc>,
    pub ultima_atualizacao: DateTime<Utc>,
    pub ativo: bool,
    pub metadados: serde_json::Value,
}

#[async_trait]
pub trait ClienteRepository: Send + Sync {
    async fn criar(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        nome_fantasia: &str,
        tipo: Option<&str>,
        cnpj: Option<&str>,
        cpf: Option<&str>,
    ) -> Result<Cliente, DbError>;

    async fn buscar_por_id(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        id: i32,
    ) -> Result<Option<Cliente>, DbError>;

    async fn adicionar_contato(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        cliente_id: i32,
        contato_id: i32,
    ) -> Result<(), DbError>;

    async fn remover_contato(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        cliente_id: i32,
        contato_id: i32,
    ) -> Result<(), DbError>;

    async fn listar_ativos(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Cliente>, DbError>;
}

pub struct PostgresClienteRepository;

#[async_trait]
impl ClienteRepository for PostgresClienteRepository {
    #[tracing::instrument(skip_all)]
    async fn criar(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        nome_fantasia: &str,
        tipo: Option<&str>,
        cnpj: Option<&str>,
        cpf: Option<&str>,
    ) -> Result<Cliente, DbError> {
        ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
        let row = sqlx::query_as!(
            Cliente,
            r#"INSERT INTO oraculo_cliente (tenant_id, nome_fantasia, tipo, cnpj, cpf)
               VALUES ($1, $2, $3, $4, $5)
               RETURNING id, tenant_id, nome_fantasia, slug, razao_social, tipo,
                         cnpj, cpf, telefone, site, ramo_atividade, observacoes, cargo_responsavel,
                         cep, logradouro, numero, complemento, bairro, cidade, uf, pais,
                         data_cadastro, ultima_atualizacao, ativo, metadados"#,
            ctx.tenant_id,
            nome_fantasia,
            tipo,
            cnpj,
            cpf
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(DbError::from_sqlx_unique)?;
        Ok(row)
    }

    #[tracing::instrument(skip_all, fields(id = id))]
    async fn buscar_por_id(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        id: i32,
    ) -> Result<Option<Cliente>, DbError> {
        let row = sqlx::query_as!(
            Cliente,
            r#"SELECT id, tenant_id, nome_fantasia, slug, razao_social, tipo,
                      cnpj, cpf, telefone, site, ramo_atividade, observacoes, cargo_responsavel,
                      cep, logradouro, numero, complemento, bairro, cidade, uf, pais,
                      data_cadastro, ultima_atualizacao, ativo, metadados
               FROM oraculo_cliente
               WHERE tenant_id = $1 AND id = $2"#,
            ctx.tenant_id,
            id
        )
        .fetch_optional(&mut **tx)
        .await?;
        Ok(row)
    }

    #[tracing::instrument(skip_all, fields(cliente_id = cliente_id, contato_id = contato_id))]
    async fn adicionar_contato(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        cliente_id: i32,
        contato_id: i32,
    ) -> Result<(), DbError> {
        ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
        sqlx::query!(
            r#"INSERT INTO oraculo_cliente_contatos (tenant_id, cliente_id, contato_id)
               VALUES ($1, $2, $3) ON CONFLICT DO NOTHING"#,
            ctx.tenant_id,
            cliente_id,
            contato_id
        )
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    #[tracing::instrument(skip_all, fields(cliente_id = cliente_id, contato_id = contato_id))]
    async fn remover_contato(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        cliente_id: i32,
        contato_id: i32,
    ) -> Result<(), DbError> {
        ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
        sqlx::query!(
            "DELETE FROM oraculo_cliente_contatos
             WHERE tenant_id = $1 AND cliente_id = $2 AND contato_id = $3",
            ctx.tenant_id,
            cliente_id,
            contato_id
        )
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    #[tracing::instrument(skip_all, fields(limit = limit, offset = offset))]
    async fn listar_ativos(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Cliente>, DbError> {
        ctx.exigir_qualquer(&["clientes:read", "tenant:admin"])?;
        let rows = sqlx::query_as!(
            Cliente,
            r#"SELECT id, tenant_id, nome_fantasia, slug, razao_social, tipo,
                      cnpj, cpf, telefone, site, ramo_atividade, observacoes, cargo_responsavel,
                      cep, logradouro, numero, complemento, bairro, cidade, uf, pais,
                      data_cadastro, ultima_atualizacao, ativo, metadados
               FROM oraculo_cliente
               WHERE tenant_id = $1 AND ativo = true AND excluido_em IS NULL
               ORDER BY nome_fantasia
               LIMIT $2 OFFSET $3"#,
            ctx.tenant_id,
            limit,
            offset
        )
        .fetch_all(&mut **tx)
        .await?;
        Ok(rows)
    }
}

// ---------------------------------------------------------------------------
// B10 (N11 E5) — clientes (PJ/PF) na tela, e o vínculo com os contatos.
//
// Consultas sem macro, para não depender do cache offline do sqlx.
// ---------------------------------------------------------------------------

/// Os campos editáveis de um cliente. `None` = vazio.
#[derive(Clone, Default, PartialEq)]
pub struct DadosCliente {
    pub nome_fantasia: String,
    pub razao_social: Option<String>,
    /// `pj` | `pf`.
    pub tipo: Option<String>,
    /// Só dígitos.
    pub cnpj: Option<String>,
    /// Só dígitos.
    pub cpf: Option<String>,
    pub telefone: Option<String>,
    pub site: Option<String>,
    pub ramo_atividade: Option<String>,
    pub observacoes: Option<String>,
    pub cargo_responsavel: Option<String>,
    pub cep: Option<String>,
    pub logradouro: Option<String>,
    pub numero: Option<String>,
    pub complemento: Option<String>,
    pub bairro: Option<String>,
    pub cidade: Option<String>,
    pub uf: Option<String>,
    /// C2 (plano 44) — e-mail da empresa.
    pub email: Option<String>,
    /// C2 — o retrato do cartão CNPJ a gravar. `None` = não mexe no que já
    /// está gravado (o update sem "anexar" não apaga o retrato). Só o
    /// `runtime_api` preenche, a partir do cache da consulta.
    pub cartao: Option<RetratoCnpj>,
}

/// C2 (plano 44) — o retrato somente leitura do cartão CNPJ.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct RetratoCnpj {
    /// O cartão (JSON do `CartaoCnpj`, sem QSA).
    pub cartao: serde_json::Value,
    /// Quando a fonte foi consultada.
    pub consultado_em: chrono::DateTime<chrono::Utc>,
    /// Rótulo da fonte (`BrasilAPI`…).
    pub fonte: String,
}

/// Um cliente como a tela o mostra: textos vazios em vez de nulos, e quantos
/// contatos estão ligados a ele.
#[derive(Clone, Default, PartialEq, serde::Serialize)]
pub struct ClienteResumo {
    /// Campos que a IA preencheu a partir da conversa (ex.: `cep`).
    pub campos_pela_ia: Vec<String>,
    pub id: i32,
    pub nome_fantasia: String,
    pub razao_social: String,
    pub tipo: String,
    pub cnpj: String,
    pub cpf: String,
    pub telefone: String,
    pub site: String,
    pub ramo_atividade: String,
    pub observacoes: String,
    pub cargo_responsavel: String,
    pub cep: String,
    pub logradouro: String,
    pub numero: String,
    pub complemento: String,
    pub bairro: String,
    pub cidade: String,
    pub uf: String,
    pub ativo: bool,
    pub contatos: i64,
    /// C2 — e-mail da empresa.
    pub email: String,
    /// C2 — o retrato do cartão CNPJ, quando anexado.
    pub cartao_cnpj: Option<serde_json::Value>,
    pub cartao_cnpj_em: Option<chrono::DateTime<chrono::Utc>>,
    pub cartao_cnpj_fonte: String,
}

/// Texto que o `Debug` escreve como está, sem as aspas que `&str` ganharia.
struct Cru(&'static str);

impl std::fmt::Debug for Cru {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

/// CPF/CNPJ não aparecem em `Debug`: log e panic imprimem `Debug`, e documento
/// é dado pessoal (V5 do plano de vínculo). O valor segue para o banco e a API
/// pelos campos normais; só a formatação de depuração é mascarada (ver os
/// `impl Debug` de `Cliente`, `DadosCliente` e `ClienteResumo` abaixo).
fn redigido(valor: &Option<String>) -> Cru {
    match valor {
        Some(v) if !v.is_empty() => Cru("Some([REDIGIDO])"),
        Some(_) => Cru("Some(\"\")"),
        None => Cru("None"),
    }
}

fn redigido_texto(valor: &str) -> Cru {
    if valor.is_empty() {
        Cru("\"\"")
    } else {
        Cru("[REDIGIDO]")
    }
}

impl std::fmt::Debug for Cliente {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cliente")
            .field("id", &self.id)
            .field("tenant_id", &self.tenant_id)
            .field("nome_fantasia", &self.nome_fantasia)
            .field("slug", &self.slug)
            .field("tipo", &self.tipo)
            .field("cnpj", &redigido(&self.cnpj))
            .field("cpf", &redigido(&self.cpf))
            .field("ativo", &self.ativo)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for DadosCliente {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DadosCliente")
            .field("nome_fantasia", &self.nome_fantasia)
            .field("razao_social", &self.razao_social)
            .field("tipo", &self.tipo)
            .field("cnpj", &redigido(&self.cnpj))
            .field("cpf", &redigido(&self.cpf))
            .field("telefone", &self.telefone)
            .field("site", &self.site)
            .field("ramo_atividade", &self.ramo_atividade)
            .field("observacoes", &self.observacoes)
            .field("cargo_responsavel", &self.cargo_responsavel)
            .field("cep", &self.cep)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for ClienteResumo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClienteResumo")
            .field("id", &self.id)
            .field("nome_fantasia", &self.nome_fantasia)
            .field("razao_social", &self.razao_social)
            .field("tipo", &self.tipo)
            .field("cnpj", &redigido_texto(&self.cnpj))
            .field("cpf", &redigido_texto(&self.cpf))
            .field("telefone", &self.telefone)
            .field("ativo", &self.ativo)
            .field("contatos", &self.contatos)
            .field("campos_pela_ia", &self.campos_pela_ia)
            .finish_non_exhaustive()
    }
}

/// Um contato ligado a um cliente.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ContatoVinculado {
    pub id: i32,
    pub nome: String,
    pub telefone: String,
    /// F2 (plano 47)
    pub cargo: String,
}

// Duas consultas inteiras em vez de uma lista de colunas interpolada: o sqlx
// recusa SQL montado em tempo de execução sem auditoria, e aqui não há nada
// dinâmico além dos parâmetros.
const SQL_LISTAR_CLIENTES: &str = r#"SELECT c.id, c.nome_fantasia,
    COALESCE(c.razao_social, '') AS razao_social, COALESCE(c.tipo, '') AS tipo,
    COALESCE(c.cnpj, '') AS cnpj, COALESCE(c.cpf, '') AS cpf,
    COALESCE(c.telefone, '') AS telefone, COALESCE(c.site, '') AS site,
    COALESCE(c.ramo_atividade, '') AS ramo_atividade,
    COALESCE(c.observacoes, '') AS observacoes, COALESCE(c.cargo_responsavel, '') AS cargo_responsavel, COALESCE(c.cep, '') AS cep,
    COALESCE(c.logradouro, '') AS logradouro, COALESCE(c.numero, '') AS numero,
    COALESCE(c.complemento, '') AS complemento, COALESCE(c.bairro, '') AS bairro,
    COALESCE(c.cidade, '') AS cidade, COALESCE(c.uf, '') AS uf, c.ativo,
    COALESCE(c.campos_pela_ia, '{}') AS campos_pela_ia,
    COALESCE(c.email, '') AS email, c.cartao_cnpj, c.cartao_cnpj_em,
    COALESCE(c.cartao_cnpj_fonte, '') AS cartao_cnpj_fonte,
    (SELECT COUNT(*) FROM oraculo_cliente_contatos cc
       JOIN oraculo_contato o ON o.id = cc.contato_id AND o.tenant_id = cc.tenant_id
      WHERE cc.tenant_id = c.tenant_id AND cc.cliente_id = c.id
        AND o.excluido_em IS NULL) AS contatos
           FROM oraculo_cliente c
           WHERE c.tenant_id = $1 AND c.excluido_em IS NULL AND ($2 OR c.ativo)
             AND ($3 = '' OR c.nome_fantasia ILIKE '%' || $3 || '%'
                  OR COALESCE(c.razao_social, '') ILIKE '%' || $3 || '%'
                  OR COALESCE(c.cnpj, '') ILIKE '%' || $3 || '%'
                  OR COALESCE(c.cpf, '') LIKE '%' || $3 || '%'
                  -- Documento digitado com máscara ("123.456.789-09") casa
                  -- pelos dígitos. Só quando o termo não tem letra: "Loja
                  -- 2000" procura nome, não documento.
                  OR ($3 !~ '[[:alpha:]]'
                      AND length(regexp_replace($3, '\D', '', 'g')) >= 4
                      AND (regexp_replace(COALESCE(c.cnpj, ''), '\D', '', 'g')
                               LIKE '%' || regexp_replace($3, '\D', '', 'g') || '%'
                           OR regexp_replace(COALESCE(c.cpf, ''), '\D', '', 'g')
                               LIKE '%' || regexp_replace($3, '\D', '', 'g') || '%'))
                  -- Telefone casa só por dígitos (a busca pode vir com máscara),
                  -- e só com 4+ dígitos, para não casar tudo com um termo curto.
                  OR (length(regexp_replace($3, '\D', '', 'g')) >= 4
                      AND regexp_replace(COALESCE(c.telefone, ''), '\D', '', 'g')
                          LIKE '%' || regexp_replace($3, '\D', '', 'g') || '%'))
           ORDER BY c.ativo DESC, c.nome_fantasia
           LIMIT $4"#;

const SQL_BUSCAR_CLIENTE: &str = r#"SELECT c.id, c.nome_fantasia,
    COALESCE(c.razao_social, '') AS razao_social, COALESCE(c.tipo, '') AS tipo,
    COALESCE(c.cnpj, '') AS cnpj, COALESCE(c.cpf, '') AS cpf,
    COALESCE(c.telefone, '') AS telefone, COALESCE(c.site, '') AS site,
    COALESCE(c.ramo_atividade, '') AS ramo_atividade,
    COALESCE(c.observacoes, '') AS observacoes, COALESCE(c.cargo_responsavel, '') AS cargo_responsavel, COALESCE(c.cep, '') AS cep,
    COALESCE(c.logradouro, '') AS logradouro, COALESCE(c.numero, '') AS numero,
    COALESCE(c.complemento, '') AS complemento, COALESCE(c.bairro, '') AS bairro,
    COALESCE(c.cidade, '') AS cidade, COALESCE(c.uf, '') AS uf, c.ativo,
    COALESCE(c.campos_pela_ia, '{}') AS campos_pela_ia,
    COALESCE(c.email, '') AS email, c.cartao_cnpj, c.cartao_cnpj_em,
    COALESCE(c.cartao_cnpj_fonte, '') AS cartao_cnpj_fonte,
    (SELECT COUNT(*) FROM oraculo_cliente_contatos cc
       JOIN oraculo_contato o ON o.id = cc.contato_id AND o.tenant_id = cc.tenant_id
      WHERE cc.tenant_id = c.tenant_id AND cc.cliente_id = c.id
        AND o.excluido_em IS NULL) AS contatos
           FROM oraculo_cliente c
           WHERE c.tenant_id = $1 AND c.id = $2 AND c.excluido_em IS NULL"#;

fn cliente_da_linha(row: &sqlx::postgres::PgRow) -> Result<ClienteResumo, DbError> {
    use sqlx::Row;
    Ok(ClienteResumo {
        id: row.try_get("id")?,
        nome_fantasia: row.try_get("nome_fantasia")?,
        razao_social: row.try_get("razao_social")?,
        tipo: row.try_get("tipo")?,
        cnpj: row.try_get("cnpj")?,
        cpf: row.try_get("cpf")?,
        telefone: row.try_get("telefone")?,
        site: row.try_get("site")?,
        ramo_atividade: row.try_get("ramo_atividade")?,
        observacoes: row.try_get("observacoes")?,
        cargo_responsavel: row.try_get("cargo_responsavel")?,
        cep: row.try_get("cep")?,
        campos_pela_ia: row.try_get("campos_pela_ia")?,
        logradouro: row.try_get("logradouro")?,
        numero: row.try_get("numero")?,
        complemento: row.try_get("complemento")?,
        bairro: row.try_get("bairro")?,
        cidade: row.try_get("cidade")?,
        uf: row.try_get("uf")?,
        ativo: row.try_get("ativo")?,
        contatos: row.try_get("contatos")?,
        email: row.try_get("email")?,
        cartao_cnpj: row.try_get("cartao_cnpj")?,
        cartao_cnpj_em: row.try_get("cartao_cnpj_em")?,
        cartao_cnpj_fonte: row.try_get("cartao_cnpj_fonte")?,
    })
}

/// Clientes do tenant, ativos primeiro. `busca` casa nome fantasia, razão social,
/// documento e telefone (por dígitos); vazia = sem filtro.
pub async fn listar_clientes(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    busca: &str,
    incluir_inativos: bool,
    limite: i64,
) -> Result<Vec<ClienteResumo>, DbError> {
    ctx.exigir_qualquer(&["clientes:read", "tenant:admin"])?;
    let linhas = sqlx::query(SQL_LISTAR_CLIENTES)
        .bind(ctx.tenant_id)
        .bind(incluir_inativos)
        .bind(busca)
        .bind(limite)
        .fetch_all(&mut **tx)
        .await?;
    linhas.iter().map(cliente_da_linha).collect()
}

pub async fn buscar_cliente(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    id: i32,
) -> Result<Option<ClienteResumo>, DbError> {
    ctx.exigir_qualquer(&["clientes:read", "tenant:admin"])?;
    let linha = sqlx::query(SQL_BUSCAR_CLIENTE)
        .bind(ctx.tenant_id)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?;
    linha.as_ref().map(cliente_da_linha).transpose()
}

pub async fn criar_cliente(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    d: &DadosCliente,
) -> Result<i32, DbError> {
    ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
    let (id,): (i32,) = sqlx::query_as(
        r#"INSERT INTO oraculo_cliente
             (tenant_id, nome_fantasia, razao_social, tipo, cnpj, cpf, telefone,
              site, ramo_atividade, observacoes, cep, logradouro, numero,
              complemento, bairro, cidade, uf, cargo_responsavel, email,
              cartao_cnpj, cartao_cnpj_em, cartao_cnpj_fonte)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14,
                   $15, $16, $17, $18, $19, $20, $21, $22)
           RETURNING id"#,
    )
    .bind(ctx.tenant_id)
    .bind(&d.nome_fantasia)
    .bind(&d.razao_social)
    .bind(&d.tipo)
    .bind(&d.cnpj)
    .bind(&d.cpf)
    .bind(&d.telefone)
    .bind(&d.site)
    .bind(&d.ramo_atividade)
    .bind(&d.observacoes)
    .bind(&d.cep)
    .bind(&d.logradouro)
    .bind(&d.numero)
    .bind(&d.complemento)
    .bind(&d.bairro)
    .bind(&d.cidade)
    .bind(&d.uf)
    .bind(&d.cargo_responsavel)
    .bind(&d.email)
    .bind(d.cartao.as_ref().map(|r| &r.cartao))
    .bind(d.cartao.as_ref().map(|r| r.consultado_em))
    .bind(d.cartao.as_ref().map(|r| &r.fonte))
    .fetch_one(&mut **tx)
    .await
    // CPF/CNPJ é único por tenant: o chamador distingue a repetição das
    // outras falhas para dizer ao atendente o que houve.
    .map_err(DbError::from_sqlx_unique)?;
    Ok(id)
}

/// Quais campos a edição muda — é o que vai para a auditoria, nunca o valor.
pub fn campos_alterados(antes: &ClienteResumo, depois: &DadosCliente) -> Vec<&'static str> {
    let texto = |v: &Option<String>| v.clone().unwrap_or_default();
    let pares: [(&'static str, &str, String); 18] = [
        (
            "nome_fantasia",
            &antes.nome_fantasia,
            depois.nome_fantasia.clone(),
        ),
        (
            "razao_social",
            &antes.razao_social,
            texto(&depois.razao_social),
        ),
        ("tipo", &antes.tipo, texto(&depois.tipo)),
        ("cnpj", &antes.cnpj, texto(&depois.cnpj)),
        ("cpf", &antes.cpf, texto(&depois.cpf)),
        ("telefone", &antes.telefone, texto(&depois.telefone)),
        ("site", &antes.site, texto(&depois.site)),
        (
            "ramo_atividade",
            &antes.ramo_atividade,
            texto(&depois.ramo_atividade),
        ),
        (
            "observacoes",
            &antes.observacoes,
            texto(&depois.observacoes),
        ),
        ("cep", &antes.cep, texto(&depois.cep)),
        ("logradouro", &antes.logradouro, texto(&depois.logradouro)),
        ("numero", &antes.numero, texto(&depois.numero)),
        (
            "complemento",
            &antes.complemento,
            texto(&depois.complemento),
        ),
        ("bairro", &antes.bairro, texto(&depois.bairro)),
        ("cidade", &antes.cidade, texto(&depois.cidade)),
        ("uf", &antes.uf, texto(&depois.uf)),
        (
            "cargo_responsavel",
            &antes.cargo_responsavel,
            texto(&depois.cargo_responsavel),
        ),
        ("email", &antes.email, texto(&depois.email)),
    ];
    let mut campos: Vec<&'static str> = pares
        .into_iter()
        .filter(|(_, a, d)| *a != d.as_str())
        .map(|(campo, _, _)| campo)
        .collect();
    // C2 — anexar o cartão é mudança, mesmo com os demais campos iguais
    // (é o caso de "Buscar" de novo num cliente já cadastrado).
    if depois.cartao.is_some() {
        campos.push("cartao_cnpj");
    }
    campos
}

pub async fn atualizar_cliente(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    id: i32,
    d: &DadosCliente,
) -> Result<bool, DbError> {
    ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
    let res = sqlx::query(
        r#"UPDATE oraculo_cliente
           SET nome_fantasia = $3, razao_social = $4, tipo = $5, cnpj = $6,
               cpf = $7, telefone = $8, site = $9, ramo_atividade = $10,
               observacoes = $11, cep = $12, logradouro = $13, numero = $14,
               complemento = $15, bairro = $16, cidade = $17, uf = $18,
               cargo_responsavel = $19, email = $20,
               -- C2: sem retrato novo ($21 nulo), o gravado fica.
               cartao_cnpj = COALESCE($21, cartao_cnpj),
               cartao_cnpj_em = CASE WHEN $21 IS NULL THEN cartao_cnpj_em ELSE $22 END,
               cartao_cnpj_fonte = CASE WHEN $21 IS NULL THEN cartao_cnpj_fonte ELSE $23 END,
               campos_pela_ia = array_remove(array_remove(array_remove(array_remove(
                   array_remove(array_remove(array_remove(campos_pela_ia,
                   CASE WHEN cep IS DISTINCT FROM $12 THEN 'cep' ELSE '' END),
                   CASE WHEN logradouro IS DISTINCT FROM $13 THEN 'logradouro' ELSE '' END),
                   CASE WHEN numero IS DISTINCT FROM $14 THEN 'numero' ELSE '' END),
                   CASE WHEN complemento IS DISTINCT FROM $15 THEN 'complemento' ELSE '' END),
                   CASE WHEN bairro IS DISTINCT FROM $16 THEN 'bairro' ELSE '' END),
                   CASE WHEN cidade IS DISTINCT FROM $17 THEN 'cidade' ELSE '' END),
                   CASE WHEN uf IS DISTINCT FROM $18 THEN 'uf' ELSE '' END),
               ultima_atualizacao = NOW()
           WHERE tenant_id = $1 AND id = $2 AND excluido_em IS NULL"#,
    )
    .bind(ctx.tenant_id)
    .bind(id)
    .bind(&d.nome_fantasia)
    .bind(&d.razao_social)
    .bind(&d.tipo)
    .bind(&d.cnpj)
    .bind(&d.cpf)
    .bind(&d.telefone)
    .bind(&d.site)
    .bind(&d.ramo_atividade)
    .bind(&d.observacoes)
    .bind(&d.cep)
    .bind(&d.logradouro)
    .bind(&d.numero)
    .bind(&d.complemento)
    .bind(&d.bairro)
    .bind(&d.cidade)
    .bind(&d.uf)
    .bind(&d.cargo_responsavel)
    .bind(&d.email)
    .bind(d.cartao.as_ref().map(|r| &r.cartao))
    .bind(d.cartao.as_ref().map(|r| r.consultado_em))
    .bind(d.cartao.as_ref().map(|r| &r.fonte))
    .execute(&mut **tx)
    .await
    .map_err(DbError::from_sqlx_unique)?;
    Ok(res.rows_affected() > 0)
}

/// V3 — grava o CEP no cliente vinculado ao atendimento, só se ele ainda não
/// tem CEP. Devolve o id do cliente gravado, ou `None` se não havia o que gravar.
pub async fn preencher_cep_vazio(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    atendimento_id: i32,
    cep: &str,
) -> Result<Option<i32>, DbError> {
    ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
    let id: Option<(i32,)> = sqlx::query_as(
        r#"UPDATE oraculo_cliente
           SET cep = $3, campos_pela_ia = array_append(campos_pela_ia, 'cep'),
               ultima_atualizacao = NOW()
           WHERE tenant_id = $1 AND excluido_em IS NULL
             AND (cep IS NULL OR cep = '')
             AND id = (
               SELECT cc.cliente_id FROM oraculo_cliente_contatos cc
               JOIN oraculo_atendimento a
                 ON a.contato_id = cc.contato_id AND a.tenant_id = cc.tenant_id
               JOIN oraculo_cliente vivo
                 ON vivo.id = cc.cliente_id AND vivo.tenant_id = cc.tenant_id
               WHERE a.tenant_id = $1 AND a.id = $2 AND vivo.excluido_em IS NULL
               ORDER BY cc.principal DESC, cc.cliente_id LIMIT 1
             )
           RETURNING id"#,
    )
    .bind(ctx.tenant_id)
    .bind(atendimento_id)
    .bind(cep)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(id.map(|(i,)| i))
}

/// V3 — o texto que a IA leu: o `conteudo` das mensagens da rajada, na ordem
/// de `mensagens_ids`, unido por `\n` (ver
/// [`super::endereco::montar_texto_de_origem`]). Só mensagens deste tenant e
/// deste atendimento entram. `None` quando nenhuma é encontrada.
pub async fn texto_de_origem(
    tx: &mut Transaction<'_, Postgres>,
    tenant_id: Uuid,
    atendimento_id: i32,
    mensagens_ids: &[i32],
) -> Result<Option<String>, DbError> {
    let linhas = linhas_de_origem(tx, tenant_id, atendimento_id, mensagens_ids).await?;
    Ok(super::endereco::montar_texto_de_origem(
        mensagens_ids,
        &linhas,
    ))
}

/// V3 — `(id, conteudo)` das mensagens de origem, em ordem qualquer. Só
/// mensagens deste tenant e deste atendimento: id de outra conversa que
/// venha na lista é ignorado. Quem precisa do texto junto usa
/// [`texto_de_origem`]; quem precisa saber de qual mensagem saiu uma frase
/// usa [`super::endereco::mensagem_da_frase`].
pub async fn linhas_de_origem(
    tx: &mut Transaction<'_, Postgres>,
    tenant_id: Uuid,
    atendimento_id: i32,
    mensagens_ids: &[i32],
) -> Result<Vec<(i32, String)>, DbError> {
    if mensagens_ids.is_empty() {
        return Ok(Vec::new());
    }
    let linhas: Vec<(i32, String)> = sqlx::query_as(
        "SELECT id, conteudo FROM oraculo_mensagem \
         WHERE tenant_id = $1 AND atendimento_id = $2 AND id = ANY($3)",
    )
    .bind(tenant_id)
    .bind(atendimento_id)
    .bind(mensagens_ids)
    .fetch_all(&mut **tx)
    .await?;
    Ok(linhas)
}

/// V3 — o cliente já cadastrado com este CPF/CNPJ (sem máscara), quando o
/// contato do atendimento ainda não está ligado a ele. É a base da sugestão
/// de vínculo: a IA não vincula, só aponta (D2).
///
/// Compara pelos dígitos dos dois lados: cadastro antigo pode ter o documento
/// gravado com máscara. Cliente inativo também conta — o documento é dele, e
/// criar outro esbarraria no índice único. `None` quando não há cliente, ou
/// quando o contato já é dele.
pub async fn cliente_do_documento_sem_vinculo(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    atendimento_id: i32,
    documento: &str,
) -> Result<Option<i32>, DbError> {
    ctx.exigir_qualquer(&["clientes:read", "tenant:admin"])?;
    // C0 (plano 44): CNPJ pode ter letras. Compara letras e dígitos, sem
    // máscara e em maiúsculas; CPF (11) continua só com dígitos.
    let digitos: String = documento
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let cpf = digitos.len() == 11 && digitos.chars().all(|c| c.is_ascii_digit());
    if !cpf && digitos.len() != 14 {
        return Ok(None);
    }
    let id: Option<(i32,)> = sqlx::query_as(
        r#"SELECT c.id
           FROM oraculo_cliente c
           WHERE c.tenant_id = $1 AND c.excluido_em IS NULL
             AND (regexp_replace(COALESCE(c.cpf, ''), '\D', '', 'g') = $3
                  OR upper(regexp_replace(COALESCE(c.cnpj, ''), '[^0-9A-Za-z]', '', 'g')) = $3)
             AND NOT EXISTS (
               SELECT 1
               FROM oraculo_cliente_contatos cc
               JOIN oraculo_atendimento a
                 ON a.contato_id = cc.contato_id AND a.tenant_id = cc.tenant_id
               WHERE cc.tenant_id = $1 AND cc.cliente_id = c.id AND a.id = $2
             )
           ORDER BY c.ativo DESC, c.id
           LIMIT 1"#,
    )
    .bind(ctx.tenant_id)
    .bind(atendimento_id)
    .bind(&digitos)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(id.map(|(i,)| i))
}

/// Um valor de campo que a IA extraiu, pronto para gravar no atendimento.
#[derive(Debug, Clone)]
pub struct ValorExtraidoPelaIa {
    pub atendimento_id: i32,
    pub campo_id: i64,
    pub valor: serde_json::Value,
    pub confianca: f64,
    pub mensagem_origem_id: Option<i32>,
}

/// V3 — grava o valor que a IA extraiu e, quando ele é um CPF/CNPJ, procura
/// o cliente a sugerir. As duas coisas na transação de quem chama, nesta
/// ordem, e com o erro da busca devolvido a quem chama.
///
/// É este encadeamento que impede o documento de ficar gravado sem a
/// sugestão: se a busca falhar, quem chama recebe `Err`, não confirma a
/// transação, e o valor também não entra — a próxima extração refaz as duas
/// coisas. Com a busca fora daqui, uma falha deixava o documento gravado e a
/// sugestão sem trilha para sempre (o valor "já estava" na vez seguinte).
///
/// `documento` só vem preenchido para campo do tipo cpf/cnpj cujo valor ainda
/// não estava gravado; quem decide isso é o chamador. Devolve
/// `(gravou, cliente a sugerir)`. `gravou == false` é a guarda do
/// `ValorCampoRepository::upsert_da_ia` operando (gente no caminho): nesse
/// caso nem se procura cliente.
pub async fn gravar_valor_da_ia_e_sugerir_vinculo(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    extraido: ValorExtraidoPelaIa,
    documento: Option<&str>,
) -> Result<(bool, Option<i32>), DbError> {
    use crate::atendimentos::campos::{PostgresValorCampoRepository, ValorCampoRepository};

    let atendimento_id = extraido.atendimento_id;
    let gravou = PostgresValorCampoRepository
        .upsert_da_ia(
            tx,
            ctx,
            atendimento_id,
            extraido.campo_id,
            extraido.valor,
            extraido.confianca,
            extraido.mensagem_origem_id,
        )
        .await?;
    if !gravou {
        return Ok((false, None));
    }
    let sugerido = match documento {
        Some(doc) => cliente_do_documento_sem_vinculo(tx, ctx, atendimento_id, doc).await?,
        None => None,
    };
    Ok((true, sugerido))
}

/// V3 — grava os campos de endereço que a IA extraiu das mensagens de origem
/// (a rajada inteira que a IA leu). Só preenche campo vazio, e só com valor
/// que aparece no texto do cliente. Devolve as colunas gravadas.
pub async fn preencher_enderecos_vazios(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    atendimento_id: i32,
    mensagens_ids: &[i32],
    candidatos: &[(&'static str, String)],
) -> Result<Vec<&'static str>, DbError> {
    ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
    let Some(texto) = texto_de_origem(tx, ctx.tenant_id, atendimento_id, mensagens_ids).await?
    else {
        return Ok(Vec::new());
    };
    let mut gravadas = Vec::new();
    for &(coluna, ref bruto) in candidatos {
        let Some(valor) = super::endereco::valor_de_endereco(coluna, bruto, &texto) else {
            continue;
        };
        let sql = format!(
            r#"UPDATE oraculo_cliente
               SET {coluna} = $3, campos_pela_ia = array_append(campos_pela_ia, $4),
                   ultima_atualizacao = NOW()
               WHERE tenant_id = $1 AND excluido_em IS NULL
                 AND ({coluna} IS NULL OR {coluna} = '')
                 AND id = (
                   SELECT cc.cliente_id FROM oraculo_cliente_contatos cc
                   JOIN oraculo_atendimento a
                     ON a.contato_id = cc.contato_id AND a.tenant_id = cc.tenant_id
                   JOIN oraculo_cliente vivo
                     ON vivo.id = cc.cliente_id AND vivo.tenant_id = cc.tenant_id
                   WHERE a.tenant_id = $1 AND a.id = $2 AND vivo.excluido_em IS NULL
                   ORDER BY cc.principal DESC, cc.cliente_id LIMIT 1
                 )
               RETURNING id"#
        );
        // A coluna vem da whitelist de `endereco::coluna_do_slug`, nunca do cliente.
        let id: Option<(i32,)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(ctx.tenant_id)
            .bind(atendimento_id)
            .bind(valor)
            .bind(coluna)
            .fetch_optional(&mut **tx)
            .await?;
        if id.is_some() {
            gravadas.push(coluna);
        }
    }
    Ok(gravadas)
}

/// V3 — grava o e-mail lido da conversa no contato do atendimento.
///
/// Só vira o principal quando o contato não tem nenhum; com outro já gravado,
/// entra como secundário (F1 do plano 47). Devolve o id do contato gravado, ou
/// `None` se não havia o que gravar.
pub async fn preencher_email_vazio(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    atendimento_id: i32,
    email: &str,
) -> Result<Option<i32>, DbError> {
    ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
    let id: Option<(i32,)> = sqlx::query_as(
        r#"UPDATE oraculo_contato
           SET email = $3, campos_pela_ia = array_append(campos_pela_ia, 'email')
           WHERE tenant_id = $1 AND excluido_em IS NULL
             AND (email IS NULL OR email = '')
             AND id = (
               SELECT a.contato_id FROM oraculo_atendimento a
               WHERE a.tenant_id = $1 AND a.id = $2
             )
           RETURNING id"#,
    )
    .bind(ctx.tenant_id)
    .bind(atendimento_id)
    .bind(email)
    .fetch_optional(&mut **tx)
    .await?;
    if let Some((i,)) = id {
        return Ok(Some(i));
    }
    let contato: Option<(i32,)> = sqlx::query_as(
        "SELECT contato_id FROM oraculo_atendimento WHERE tenant_id = $1 AND id = $2",
    )
    .bind(ctx.tenant_id)
    .bind(atendimento_id)
    .fetch_optional(&mut **tx)
    .await?;
    let Some((contato_id,)) = contato else {
        return Ok(None);
    };
    let entrou = super::contato_emails::acrescentar_pela_ia(tx, ctx, contato_id, email).await?;
    Ok(entrou.then_some(contato_id))
}

/// Tira (ou devolve) o cliente da lista. Os vínculos com contatos ficam.
pub async fn definir_cliente_ativo(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    id: i32,
    ativo: bool,
) -> Result<bool, DbError> {
    ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
    let res = sqlx::query(
        "UPDATE oraculo_cliente SET ativo = $3, ultima_atualizacao = NOW() \
         WHERE tenant_id = $1 AND id = $2 AND excluido_em IS NULL",
    )
    .bind(ctx.tenant_id)
    .bind(id)
    .bind(ativo)
    .execute(&mut **tx)
    .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn contatos_do_cliente(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    cliente_id: i32,
) -> Result<Vec<ContatoVinculado>, DbError> {
    ctx.exigir_qualquer(&["clientes:read", "tenant:admin"])?;
    let linhas: Vec<(i32, String, String, String)> = sqlx::query_as(
        r#"SELECT o.id,
                  COALESCE(NULLIF(o.nome_contato, ''), NULLIF(o.nome_perfil_whatsapp, ''), ''),
                  COALESCE(o.telefone, ''),
                  COALESCE(o.cargo, '')
           FROM oraculo_cliente_contatos cc
           JOIN oraculo_contato o ON o.id = cc.contato_id AND o.tenant_id = cc.tenant_id
           WHERE cc.tenant_id = $1 AND cc.cliente_id = $2 AND o.excluido_em IS NULL
           ORDER BY 2, o.id"#,
    )
    .bind(ctx.tenant_id)
    .bind(cliente_id)
    .fetch_all(&mut **tx)
    .await?;
    Ok(linhas
        .into_iter()
        .map(|(id, nome, telefone, cargo)| ContatoVinculado {
            id,
            nome,
            telefone,
            cargo,
        })
        .collect())
}
/// F2 (plano 47) — trava o contato vivo: a escolha da empresa principal é
/// feita olhando todos os vínculos dele, e duas mudanças simultâneas têm de se
/// resolver uma depois da outra. `false` = o contato não existe neste tenant.
async fn travar_contato_vivo(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
) -> Result<bool, DbError> {
    let achado: Option<(i32,)> = sqlx::query_as(
        "SELECT id FROM oraculo_contato
          WHERE tenant_id = $1 AND id = $2 AND excluido_em IS NULL
          FOR UPDATE",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(achado.is_some())
}

/// Deixa o contato com uma empresa principal viva, se tiver alguma: mantém a
/// atual; sem ela (nunca houve, foi desligada ou excluída), vale a mais antiga
/// das que restam.
pub(super) async fn garantir_empresa_principal(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
) -> Result<(), DbError> {
    let escolhida: Option<(i32, bool)> = sqlx::query_as(
        "SELECT cc.id, cc.principal
           FROM oraculo_cliente_contatos cc
           JOIN oraculo_cliente cl ON cl.id = cc.cliente_id AND cl.tenant_id = cc.tenant_id
          WHERE cc.tenant_id = $1 AND cc.contato_id = $2 AND cl.excluido_em IS NULL
          ORDER BY cc.principal DESC, cc.id
          LIMIT 1",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .fetch_optional(&mut **tx)
    .await?;
    match escolhida {
        Some((vinculo_id, false)) => marcar_principal(tx, ctx, contato_id, vinculo_id).await,
        _ => Ok(()),
    }
}

/// O índice único parcial não é adiável: a principal anterior sai antes.
async fn marcar_principal(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    vinculo_id: i32,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE oraculo_cliente_contatos SET principal = FALSE
          WHERE tenant_id = $1 AND contato_id = $2 AND principal AND id <> $3",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(vinculo_id)
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "UPDATE oraculo_cliente_contatos SET principal = TRUE
          WHERE tenant_id = $1 AND contato_id = $2 AND id = $3",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(vinculo_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// F2 — uma empresa ligada ao contato.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow, serde::Serialize, serde::Deserialize)]
pub struct EmpresaDoContato {
    pub cliente_id: i32,
    pub nome: String,
    pub principal: bool,
}

/// F2 — as empresas vivas do contato, a principal primeiro.
#[tracing::instrument(skip_all, fields(contato_id = contato_id))]
pub async fn empresas_do_contato(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
) -> Result<Vec<EmpresaDoContato>, DbError> {
    ctx.exigir_qualquer(&["clientes:read", "clientes:write", "tenant:admin"])?;
    Ok(sqlx::query_as(
        "SELECT cc.cliente_id, cl.nome_fantasia AS nome, cc.principal
           FROM oraculo_cliente_contatos cc
           JOIN oraculo_cliente cl ON cl.id = cc.cliente_id AND cl.tenant_id = cc.tenant_id
          WHERE cc.tenant_id = $1 AND cc.contato_id = $2 AND cl.excluido_em IS NULL
          ORDER BY cc.principal DESC, cc.cliente_id",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .fetch_all(&mut **tx)
    .await?)
}

/// F2 — troca a empresa principal do contato. `false` = o contato, a empresa ou
/// o vínculo entre os dois não existe neste tenant.
#[tracing::instrument(skip_all, fields(contato_id = contato_id, cliente_id = cliente_id))]
pub async fn definir_empresa_principal(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
    cliente_id: i32,
) -> Result<bool, DbError> {
    ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
    if !travar_contato_vivo(tx, ctx, contato_id).await? {
        return Ok(false);
    }
    let vinculo: Option<(i32,)> = sqlx::query_as(
        "SELECT cc.id
           FROM oraculo_cliente_contatos cc
           JOIN oraculo_cliente cl ON cl.id = cc.cliente_id AND cl.tenant_id = cc.tenant_id
          WHERE cc.tenant_id = $1 AND cc.contato_id = $2 AND cc.cliente_id = $3
            AND cl.excluido_em IS NULL",
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(cliente_id)
    .fetch_optional(&mut **tx)
    .await?;
    let Some((vinculo_id,)) = vinculo else {
        return Ok(false);
    };
    marcar_principal(tx, ctx, contato_id, vinculo_id).await?;
    Ok(true)
}

/// Liga ou desliga um contato de um cliente. `false` quando um dos dois não é
/// deste tenant.
///
/// A conferência é explícita: a chave estrangeira aceita um id de contato de
/// outro tenant (a RLS não vale para a checagem de FK), e sem ela dava para ligar
/// o cliente a um contato alheio.
pub async fn vincular_contato(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    cliente_id: i32,
    contato_id: i32,
    vincular: bool,
) -> Result<bool, DbError> {
    ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
    let (cliente_existe,): (bool,) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM oraculo_cliente
                         WHERE tenant_id = $1 AND id = $2 AND excluido_em IS NULL)",
    )
    .bind(ctx.tenant_id)
    .bind(cliente_id)
    .fetch_one(&mut **tx)
    .await?;
    if !cliente_existe || !travar_contato_vivo(tx, ctx, contato_id).await? {
        return Ok(false);
    }
    let sql = if vincular {
        "INSERT INTO oraculo_cliente_contatos (tenant_id, cliente_id, contato_id, criado_em) \
         VALUES ($1, $2, $3, NOW()) ON CONFLICT DO NOTHING"
    } else {
        "DELETE FROM oraculo_cliente_contatos \
         WHERE tenant_id = $1 AND cliente_id = $2 AND contato_id = $3"
    };
    sqlx::query(sql)
        .bind(ctx.tenant_id)
        .bind(cliente_id)
        .bind(contato_id)
        .execute(&mut **tx)
        .await?;
    // O primeiro vínculo é o principal; desligar a principal promove outra.
    garantir_empresa_principal(tx, ctx, contato_id).await?;
    Ok(true)
}

#[cfg(test)]
mod tests_campos_alterados {
    use super::*;

    #[test]
    fn so_lista_o_que_mudou() {
        let antes = ClienteResumo {
            nome_fantasia: "Padaria Sol".into(),
            cnpj: "12345678000190".into(),
            cidade: "Recife".into(),
            ..Default::default()
        };
        let depois = DadosCliente {
            nome_fantasia: "Padaria Sol".into(),
            cnpj: Some("12345678000190".into()),
            cidade: Some("Olinda".into()),
            uf: Some("PE".into()),
            ..Default::default()
        };
        assert_eq!(campos_alterados(&antes, &depois), vec!["cidade", "uf"]);
    }
}
