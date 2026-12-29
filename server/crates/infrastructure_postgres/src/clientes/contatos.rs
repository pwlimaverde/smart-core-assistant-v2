use async_trait::async_trait;
use chrono::{DateTime, Utc};
use domain_contatos::cursor::CursorDaLista;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::contato_numeros;
use crate::{errors::DbError, security::RequestContext};

/// F6 — o `WHERE` da busca da tela de contatos, único para a lista e o lote.
///
/// `$1` = tenant, `$2` = texto da busca (`NULL` = sem filtro). Excluídos nunca
/// entram. A tabela entra com o apelido `c`.
///
/// F1 (plano 47) — casa nome, nome do WhatsApp, empresa ligada, qualquer
/// e-mail e qualquer número, sem depender de acento, caixa, máscara ou nono dígito
/// (`texto_de_busca` e `telefone_casa_busca`, migração 0071). Macro, e não `const`: o `sqlx` só aceita SQL estático
/// (`&'static str`) e `concat!` monta a consulta em tempo de compilação — o
/// dado do usuário segue sempre como parâmetro (`$2`).
macro_rules! filtro_da_busca {
    () => {
        "c.tenant_id = $1 AND c.excluido_em IS NULL
                 AND ($2::text IS NULL
                      OR strpos(texto_de_busca(c.nome_contato), texto_de_busca($2)) > 0
                      OR strpos(texto_de_busca(c.nome_perfil_whatsapp), texto_de_busca($2)) > 0
                      OR telefone_casa_busca(c.telefone, $2)
                      OR EXISTS (SELECT 1 FROM oraculo_contato_telefone bt
                                  WHERE bt.tenant_id = c.tenant_id AND bt.contato_id = c.id
                                    AND bt.excluido_em IS NULL
                                    AND telefone_casa_busca(bt.telefone, $2))
                      OR EXISTS (SELECT 1 FROM oraculo_contato_email be
                                  WHERE be.tenant_id = c.tenant_id AND be.contato_id = c.id
                                    AND strpos(texto_de_busca(be.email), texto_de_busca($2)) > 0)
                      OR EXISTS (SELECT 1 FROM oraculo_cliente_contatos bv
                                   JOIN oraculo_cliente bc
                                     ON bc.id = bv.cliente_id AND bc.tenant_id = bv.tenant_id
                                  WHERE bv.tenant_id = c.tenant_id AND bv.contato_id = c.id
                                    AND bc.excluido_em IS NULL
                                    AND (strpos(texto_de_busca(bc.nome_fantasia), texto_de_busca($2)) > 0
                                         OR strpos(texto_de_busca(bc.razao_social), texto_de_busca($2)) > 0)))"
    };
}

/// F1 (plano 47) — os e-mails do contato `c`, o principal primeiro, em JSON.
#[macro_export]
macro_rules! emails_do_contato {
    () => {
        "(SELECT COALESCE(jsonb_agg(jsonb_build_object(
                         'id', le.id, 'email', le.email, 'rotulo', le.rotulo,
                         'principal', le.principal, 'pela_ia', le.pela_ia)
                     ORDER BY le.principal DESC, le.id), '[]'::jsonb)
            FROM oraculo_contato_email le
           WHERE le.tenant_id = c.tenant_id AND le.contato_id = c.id)"
    };
}

/// F2 (plano 47) — o nome da empresa principal do contato `c`, ou vazio.
///
/// A principal, se estiver viva; senão a de menor id entre as vivas. É a mesma
/// ordem em toda tela, para o cartão e a ficha nunca discordarem.
#[macro_export]
macro_rules! empresa_do_contato {
    () => {
        "COALESCE((SELECT ec.nome_fantasia
                     FROM oraculo_cliente_contatos ev
                     JOIN oraculo_cliente ec
                       ON ec.id = ev.cliente_id AND ec.tenant_id = ev.tenant_id
                    WHERE ev.tenant_id = c.tenant_id AND ev.contato_id = c.id
                      AND ec.excluido_em IS NULL
                    ORDER BY ev.principal DESC, ev.cliente_id
                    LIMIT 1), '')"
    };
}

/// F2 — todas as empresas vivas do contato `c`, em JSON, a principal primeiro.
/// A primeira da lista é a que vale como principal, mesmo sem marca.
#[macro_export]
macro_rules! empresas_do_contato {
    () => {
        "(SELECT COALESCE(jsonb_agg(jsonb_build_object(
                         'cliente_id', lv.cliente_id, 'nome', lc.nome_fantasia,
                         'principal', lv.principal)
                     ORDER BY lv.principal DESC, lv.cliente_id), '[]'::jsonb)
            FROM oraculo_cliente_contatos lv
            JOIN oraculo_cliente lc
              ON lc.id = lv.cliente_id AND lc.tenant_id = lv.tenant_id
           WHERE lv.tenant_id = c.tenant_id AND lv.contato_id = c.id
             AND lc.excluido_em IS NULL)"
    };
}

/// F1/F3 (plano 47) — os números do contato `c`, o principal primeiro, em JSON,
/// cada um com a marca da lista branca. Contato sem linha na tabela de números
/// (o número é de outro contato, mais velho) mostra o da coluna.
#[macro_export]
macro_rules! numeros_do_contato {
    () => {
        concat!(
            "COALESCE((SELECT jsonb_agg(jsonb_build_object(
                         'id', ln.id, 'telefone', ln.telefone, 'rotulo', ln.rotulo,
                         'tipo', ln.tipo, 'principal', ln.principal,
                         'na_lista_branca', ",
            $crate::numero_na_lista_branca!("ln.telefone"),
            ")
                     ORDER BY ln.principal DESC, ln.id)
                FROM oraculo_contato_telefone ln
               WHERE ln.tenant_id = c.tenant_id AND ln.contato_id = c.id
                 AND ln.excluido_em IS NULL),
              CASE WHEN COALESCE(c.telefone, '') = '' THEN '[]'::jsonb
                   ELSE jsonb_build_array(jsonb_build_object(
                        'id', 0, 'telefone', c.telefone, 'rotulo', 'celular',
                        'tipo', 'telefone', 'principal', TRUE,
                        'na_lista_branca', ",
            $crate::numero_na_lista_branca!("c.telefone"),
            ")) END)"
        )
    };
}

#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize, serde::Deserialize)]
pub struct Contato {
    pub id: i32,
    pub tenant_id: Uuid,
    pub telefone: Option<String>,
    pub nome_contato: Option<String>,
    pub slug: String,
    pub email: Option<String>,
    pub nome_perfil_whatsapp: Option<String>,
    pub data_cadastro: DateTime<Utc>,
    pub ultima_interacao: DateTime<Utc>,
    pub ativo: bool,
    pub metadados: serde_json::Value,
    pub foto_perfil: Option<String>,
    pub foto_perfil_url_origem: Option<String>,
    pub cargo: Option<String>,
    pub segmento: Option<String>,
    pub observacoes: Option<String>,
}

/// Uma linha da lista de contatos da tela (`ListContatos`).
///
/// É o [`Contato`] com o que só a lista precisa. Fica fora do `Contato` para
/// não obrigar toda consulta que devolve o contato a carregar estes campos.
/// O `Deref` mantém o acesso direto (`linha.id`, `linha.ativo`); no JSON os
/// campos saem achatados, no mesmo nível dos do contato.
#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize, serde::Deserialize)]
pub struct ContatoDaLista {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub contato: Contato,
    /// F1 — última verificação da foto no provedor. `None` = nunca: a lista
    /// pede a sincronização (com teto por listagem, no `runtime_api`).
    pub foto_verificada_em: Option<DateTime<Utc>>,
    /// F2 — a IA responde a este contato? (`oraculo_contato.ia_ativa`)
    pub ia_ativa: bool,
    /// F4 — chave no R2 da última imagem que o contato mandou (não purgada),
    /// para a miniatura da lista. `None` sem imagem, ou quando quem lista não
    /// pode ver conversas (`atendimentos:read`/`tenant:admin`) ou o fluxo da
    /// conversa daquela imagem.
    pub miniatura_chave: Option<String>,
    /// A1 (plano 44) — **todos** os números do contato estão na lista branca: as
    /// mensagens dele são descartadas na entrada. Quando são só alguns, a marca
    /// está em cada número (D21 do plano 47).
    pub na_lista_branca: bool,
    /// D1 (plano 44) — de onde o contato veio (`mensagem`, `manual`,
    /// `agenda_whatsapp`, `arquivo`); `None` = legado.
    pub origem: Option<String>,
    /// F1 (plano 47) — o setor da pessoa na empresa dela.
    pub setor: Option<String>,
    /// F1 — todos os e-mails, o principal primeiro.
    pub emails: serde_json::Value,
    /// F1 — os números, o principal primeiro.
    pub numeros: serde_json::Value,
    /// F2 — as empresas vivas, a principal primeiro.
    pub empresas: serde_json::Value,
}

/// F1 (plano 47) — uma página da lista.
#[derive(Debug, Clone)]
pub struct PaginaDeContatos {
    pub itens: Vec<ContatoDaLista>,
    /// `None` = acabou.
    pub proximo: Option<CursorDaLista>,
    /// Quantos contatos casam com a busca, em todas as páginas.
    pub total: i64,
}

impl std::ops::Deref for ContatoDaLista {
    type Target = Contato;

    fn deref(&self) -> &Contato {
        &self.contato
    }
}

/// O que se pode mudar num contato já cadastrado (C4).
///
/// `None` em qualquer campo é "não mexe nisso" — diferente de string vazia,
/// que é "apaga o que estava lá". A distinção importa porque a tela manda o
/// formulário inteiro em toda edição.
#[derive(Debug, Clone, Default)]
pub struct EdicaoContato {
    pub nome_contato: Option<String>,
    pub email: Option<String>,
    pub telefone: Option<String>,
    pub cargo: Option<String>,
    pub setor: Option<String>,
    pub segmento: Option<String>,
    pub observacoes: Option<String>,
}

/// Quais campos a edição muda — é o que vai para a auditoria, nunca o valor.
///
/// Campo ausente na edição (`None`) não conta: é "não mexe". Vazio contra
/// nulo também não: apagar o que já estava vazio não é mudança.
///
/// `setor_antes` vem à parte porque o [`Contato`] é a linha das consultas
/// conferidas em compilação, que não trazem essa coluna ([`setor_do_contato`]).
pub fn campos_alterados(
    antes: &Contato,
    setor_antes: &Option<String>,
    edicao: &EdicaoContato,
) -> Vec<&'static str> {
    let pares: [(&'static str, &Option<String>, &Option<String>); 7] = [
        ("nome_contato", &antes.nome_contato, &edicao.nome_contato),
        ("email", &antes.email, &edicao.email),
        ("telefone", &antes.telefone, &edicao.telefone),
        ("cargo", &antes.cargo, &edicao.cargo),
        ("setor", setor_antes, &edicao.setor),
        ("segmento", &antes.segmento, &edicao.segmento),
        ("observacoes", &antes.observacoes, &edicao.observacoes),
    ];
    pares
        .into_iter()
        .filter(|(_, atual, novo)| {
            novo.as_deref()
                .is_some_and(|n| n != atual.as_deref().unwrap_or_default())
        })
        .map(|(campo, _, _)| campo)
        .collect()
}

#[async_trait]
pub trait ContatoRepository: Send + Sync {
    async fn salvar(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        telefone: &str,
        nome_contato: Option<&str>,
    ) -> Result<Contato, DbError>;

    /// Cadastra um contato de propósito, antes de qualquer mensagem (C4).
    ///
    /// Separado de [`ContatoRepository::salvar`], que é upsert: aquele existe
    /// para a ingestão, onde encontrar o contato de novo é o caso normal.
    /// Aqui, telefone repetido é um engano de quem digita — devolver em
    /// silêncio o contato de outra pessoa seria pior que recusar.
    async fn criar_manual(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        telefone: &str,
        nome_contato: Option<&str>,
        email: Option<&str>,
    ) -> Result<Contato, DbError>;

    /// Edita nome, e-mail e — sob condição — telefone.
    ///
    /// Devolve `Ok(false)` quando o id não existe no tenant.
    async fn atualizar(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        id: i32,
        edicao: EdicaoContato,
    ) -> Result<bool, DbError>;

    /// Some da lista sem perder o histórico: as conversas continuam
    /// referenciando o contato, e apagar de verdade as deixaria órfãs.
    async fn desativar(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        id: i32,
        ativo: bool,
    ) -> Result<bool, DbError>;

    /// Quantos atendimentos o contato já teve.
    ///
    /// É o que decide se o telefone ainda pode mudar: um contato que já
    /// conversou tem histórico amarrado àquele número, e trocá-lo passaria as
    /// mensagens de uma pessoa para outra.
    async fn contar_atendimentos(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        contato_id: i32,
    ) -> Result<i64, DbError>;

    async fn buscar_por_telefone(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        telefone: &str,
    ) -> Result<Option<Contato>, DbError>;

    /// Lista os contatos do tenant, mais recentes primeiro pela última
    /// interação — quem falou agora é quem se procura.
    ///
    /// `busca` casa contra nome, telefone e nome do perfil do WhatsApp: são as
    /// três formas de lembrar de alguém, e obrigar a escolher qual campo
    /// pesquisar seria pedir que a pessoa adivinhe como o contato foi salvo.
    /// `limite` existe porque a lista cresce sem teto com o uso.
    async fn listar_por_tenant(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        busca: Option<&str>,
        limite: i64,
    ) -> Result<Vec<ContatoDaLista>, DbError>;

    async fn buscar_por_id(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        id: i32,
    ) -> Result<Option<Contato>, DbError>;

    async fn listar_recentes(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        limit: i64,
    ) -> Result<Vec<Contato>, DbError>;

    async fn atualizar_ultima_interacao(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        contato_id: i32,
    ) -> Result<(), DbError>;
}

/// F1 (plano 47) — o setor gravado, para a auditoria comparar na edição.
pub async fn setor_do_contato(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    id: i32,
) -> Result<Option<String>, DbError> {
    let linha: Option<(Option<String>,)> =
        sqlx::query_as("SELECT setor FROM oraculo_contato WHERE tenant_id = $1 AND id = $2")
            .bind(ctx.tenant_id)
            .bind(id)
            .fetch_optional(&mut **tx)
            .await?;
    Ok(linha.and_then(|(s,)| s))
}

pub struct PostgresContatoRepository;

#[async_trait]
impl ContatoRepository for PostgresContatoRepository {
    // `telefone`/`nome_contato` são PII: `skip_all` mantém-nos fora do span.
    #[tracing::instrument(skip_all)]
    async fn salvar(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        telefone: &str,
        nome_contato: Option<&str>,
    ) -> Result<Contato, DbError> {
        ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
        // Trava do telefone: só a forma canônica é gravada.
        DbError::exigir_telefone_canonico(telefone)?;
        // O identificador do WhatsApp de alguém conhecido vale pelo telefone.
        let por_tras = contato_numeros::telefone_por_tras(tx, ctx, telefone).await?;
        let telefone = por_tras.as_deref().unwrap_or(telefone);
        // F3 (plano 47): o número pode ser de um contato que já existe, como
        // principal ou não, e em outra forma (com ou sem o nono dígito). A
        // mensagem cai nele, e não num contato novo. Só o principal renomeia.
        contato_numeros::travar(tx, ctx, telefone).await?;
        if let Some(n) = contato_numeros::achar(tx, ctx, telefone, None).await? {
            sqlx::query(
                "UPDATE oraculo_contato
                    SET nome_contato = CASE WHEN $4 THEN COALESCE($3, nome_contato)
                                            ELSE nome_contato END,
                        ultima_interacao = NOW()
                  WHERE tenant_id = $1 AND id = $2",
            )
            .bind(ctx.tenant_id)
            .bind(n.contato_id)
            .bind(nome_contato)
            .bind(n.principal)
            .execute(&mut **tx)
            .await?;
            return self
                .buscar_por_id(tx, ctx, n.contato_id)
                .await?
                .ok_or(DbError::NotFound);
        }
        // ON CONFLICT atualiza apenas nome_contato e ultima_interacao
        // F2 — o contato NOVO nasce com a IA conforme o padrão do tenant
        // (`ia_contato_novo`, fábrica desligada; tenant sem linha de
        // configuração = fábrica). O `DO UPDATE` não toca `ia_ativa`: contato
        // que já existe nunca muda de estado por receber mensagem.
        let row = sqlx::query_as!(
            Contato,
            r#"INSERT INTO oraculo_contato (tenant_id, telefone, nome_contato, ia_ativa)
               VALUES ($1, $2, $3,
                       COALESCE((SELECT ia_contato_novo FROM tenants_tenantconfig
                                  WHERE tenant_id = $1), FALSE))
               ON CONFLICT (tenant_id, telefone) WHERE excluido_em IS NULL DO UPDATE
                   SET nome_contato = COALESCE(EXCLUDED.nome_contato, oraculo_contato.nome_contato),
                       ultima_interacao = NOW()
               RETURNING id, tenant_id, telefone, nome_contato, slug, email,
                         nome_perfil_whatsapp, data_cadastro, ultima_interacao,
                         ativo, metadados, foto_perfil, foto_perfil_url_origem, cargo, segmento, observacoes"#,
            ctx.tenant_id,
            telefone,
            nome_contato
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(DbError::from_sqlx_unique)?;
        Ok(row)
    }

    // PII de novo: nada de telefone/nome/e-mail no span.
    #[tracing::instrument(skip_all)]
    async fn criar_manual(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        telefone: &str,
        nome_contato: Option<&str>,
        email: Option<&str>,
    ) -> Result<Contato, DbError> {
        ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
        DbError::exigir_telefone_canonico(telefone)?;
        contato_numeros::exigir_que_nao_seja_lid(tx, ctx, telefone).await?;
        // Sem ON CONFLICT: o unique (tenant_id, telefone) vira
        // `DbError::UniqueViolation`, e é essa a resposta certa — quem digitou
        // um número que já existe precisa saber disso, não receber a ficha
        // alheia como se tivesse acabado de criá-la.
        //
        // F3: o número secundário de alguém também já é de alguém.
        contato_numeros::travar(tx, ctx, telefone).await?;
        if contato_numeros::achar(tx, ctx, telefone, None)
            .await?
            .is_some()
        {
            return Err(DbError::UniqueViolation(
                "telefone já cadastrado em outro contato".into(),
            ));
        }
        // F2 — mesmo padrão do tenant que o contato criado pela mensagem.
        let row = sqlx::query_as!(
            Contato,
            r#"INSERT INTO oraculo_contato (tenant_id, telefone, nome_contato, email, ia_ativa)
               VALUES ($1, $2, $3, $4,
                       COALESCE((SELECT ia_contato_novo FROM tenants_tenantconfig
                                  WHERE tenant_id = $1), FALSE))
               RETURNING id, tenant_id, telefone, nome_contato, slug, email,
                         nome_perfil_whatsapp, data_cadastro, ultima_interacao,
                         ativo, metadados, foto_perfil, foto_perfil_url_origem, cargo, segmento, observacoes"#,
            ctx.tenant_id,
            telefone,
            nome_contato,
            email
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(DbError::from_sqlx_unique)?;
        // A-D9 (plano 44): entrada da lista branca sem contato, com este
        // telefone, passa a apontar para o contato recém-criado.
        crate::integracoes::whitelist::vincular_entrada_orfa(tx, ctx, row.id, telefone).await?;
        // D1 (plano 44): o cadastro manual tem origem própria (o default da
        // coluna é `mensagem`, o caminho de quem escreve ao tenant).
        sqlx::query(
            "UPDATE oraculo_contato SET origem = 'manual' WHERE tenant_id = $1 AND id = $2",
        )
        .bind(ctx.tenant_id)
        .bind(row.id)
        .execute(&mut **tx)
        .await?;
        Ok(row)
    }

    #[tracing::instrument(skip_all, fields(id = id))]
    async fn atualizar(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        id: i32,
        edicao: EdicaoContato,
    ) -> Result<bool, DbError> {
        ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
        // F0: trocar o telefone para uma forma equivalente à de OUTRO contato
        // criaria a mesma pessoa em duas linhas; recusa como o unique recusaria.
        if let Some(t) = edicao.telefone.as_deref() {
            DbError::exigir_telefone_canonico(t)?;
            contato_numeros::exigir_que_nao_seja_lid(tx, ctx, t).await?;
            contato_numeros::travar(tx, ctx, t).await?;
            if contato_numeros::achar(tx, ctx, t, Some(id))
                .await?
                .is_some()
            {
                return Err(DbError::UniqueViolation(
                    "telefone já cadastrado em outro contato".into(),
                ));
            }
        }
        // D1 (plano 44): trocar o nome à mão também deixa o anterior no
        // histórico (origem `manual`), antes do UPDATE.
        if let Some(novo) = edicao.nome_contato.as_deref() {
            sqlx::query(
                r#"INSERT INTO contato_nome_historico
                       (tenant_id, contato_id, nome_anterior, nome_novo, origem, alterado_por_id)
                   SELECT tenant_id, id, nome_contato, NULLIF($3, ''), 'manual', NULLIF($4, 0)
                     FROM oraculo_contato
                    WHERE tenant_id = $1 AND id = $2 AND excluido_em IS NULL
                      AND COALESCE(nome_contato, '') <> $3"#,
            )
            .bind(ctx.tenant_id)
            .bind(id)
            .bind(novo)
            .bind(ctx.user_id)
            .execute(&mut **tx)
            .await?;
        }
        // `COALESCE($n, coluna)` faz o `None` significar "não mexe" num
        // statement só. A alternativa seria montar o UPDATE por concatenação,
        // que é exatamente o que o parâmetro existe para evitar.
        let afetadas = sqlx::query(
            r#"UPDATE oraculo_contato
                  SET nome_contato = COALESCE($3::text, nome_contato),
                      email        = COALESCE($4::text, email),
                      telefone     = COALESCE($5::text, telefone),
                      cargo        = COALESCE($6::text, cargo),
                      segmento     = COALESCE($7::text, segmento),
                      observacoes  = COALESCE($8::text, observacoes),
                      setor        = COALESCE($9::text, setor),
                      campos_pela_ia = CASE
                          WHEN $4::text IS NOT NULL AND $4::text IS DISTINCT FROM email
                          THEN array_remove(campos_pela_ia, 'email')
                          ELSE campos_pela_ia END
                WHERE tenant_id = $1 AND id = $2 AND excluido_em IS NULL"#,
        )
        .bind(ctx.tenant_id)
        .bind(id)
        .bind(edicao.nome_contato)
        .bind(edicao.email)
        .bind(edicao.telefone)
        .bind(edicao.cargo)
        .bind(edicao.segmento)
        .bind(edicao.observacoes)
        .bind(edicao.setor)
        .execute(&mut **tx)
        .await
        .map_err(DbError::from_sqlx_unique)?
        .rows_affected();
        Ok(afetadas > 0)
    }

    #[tracing::instrument(skip_all, fields(id = id, ativo = ativo))]
    async fn desativar(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        id: i32,
        ativo: bool,
    ) -> Result<bool, DbError> {
        ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
        let afetadas = sqlx::query!(
            // Excluído não reativa: a exclusão é definitiva para o usuário.
            "UPDATE oraculo_contato SET ativo = $3
             WHERE tenant_id = $1 AND id = $2 AND excluido_em IS NULL",
            ctx.tenant_id,
            id,
            ativo
        )
        .execute(&mut **tx)
        .await?
        .rows_affected();
        Ok(afetadas > 0)
    }

    #[tracing::instrument(skip_all, fields(contato_id = contato_id))]
    async fn contar_atendimentos(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        contato_id: i32,
    ) -> Result<i64, DbError> {
        let total = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM oraculo_atendimento WHERE tenant_id = $1 AND contato_id = $2",
            ctx.tenant_id,
            contato_id
        )
        .fetch_one(&mut **tx)
        .await?;
        Ok(total.unwrap_or(0))
    }

    #[tracing::instrument(skip_all)]
    async fn buscar_por_telefone(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        telefone: &str,
    ) -> Result<Option<Contato>, DbError> {
        match contato_numeros::achar(tx, ctx, telefone, None).await? {
            Some(n) => self.buscar_por_id(tx, ctx, n.contato_id).await,
            None => Ok(None),
        }
    }

    #[tracing::instrument(skip_all, fields(id = id))]
    async fn buscar_por_id(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        id: i32,
    ) -> Result<Option<Contato>, DbError> {
        let row = sqlx::query_as!(
            Contato,
            r#"SELECT id, tenant_id, telefone, nome_contato, slug, email,
                      nome_perfil_whatsapp, data_cadastro, ultima_interacao,
                      ativo, metadados, foto_perfil, foto_perfil_url_origem, cargo, segmento, observacoes
               FROM oraculo_contato
               WHERE tenant_id = $1 AND id = $2"#,
            ctx.tenant_id,
            id
        )
        .fetch_optional(&mut **tx)
        .await?;
        Ok(row)
    }

    #[tracing::instrument(skip_all, fields(limit = limit))]
    async fn listar_recentes(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        limit: i64,
    ) -> Result<Vec<Contato>, DbError> {
        ctx.exigir_qualquer(&["clientes:read", "tenant:admin"])?;
        let rows = sqlx::query_as!(
            Contato,
            r#"SELECT id, tenant_id, telefone, nome_contato, slug, email,
                      nome_perfil_whatsapp, data_cadastro, ultima_interacao,
                      ativo, metadados, foto_perfil, foto_perfil_url_origem, cargo, segmento, observacoes
               FROM oraculo_contato
               WHERE tenant_id = $1 AND ativo = true AND excluido_em IS NULL
               ORDER BY ultima_interacao DESC
               LIMIT $2"#,
            ctx.tenant_id,
            limit
        )
        .fetch_all(&mut **tx)
        .await?;
        Ok(rows)
    }

    #[tracing::instrument(skip_all, fields(contato_id = contato_id))]
    async fn atualizar_ultima_interacao(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        contato_id: i32,
    ) -> Result<(), DbError> {
        sqlx::query!(
            "UPDATE oraculo_contato SET ultima_interacao = NOW()
             WHERE tenant_id = $1 AND id = $2",
            ctx.tenant_id,
            contato_id
        )
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    #[tracing::instrument(skip_all)]
    async fn listar_por_tenant(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        ctx: &RequestContext,
        busca: Option<&str>,
        limite: i64,
    ) -> Result<Vec<ContatoDaLista>, DbError> {
        Ok(listar_pagina(tx, ctx, busca, limite, None).await?.itens)
    }
}

/// F1 (plano 47) — folga do instante inicial da rolagem: cobre a mensagem cuja
/// transação começou antes da primeira página e terminou depois dela. Quem cai
/// na folga sem ter mudado volta repetido na última página, e o app junta por
/// id.
const FOLGA_DO_INICIO_SEGUNDOS: i64 = 120;

/// F1 — teto de contatos que se mexeram durante a rolagem devolvidos na última
/// página.
const TETO_DOS_QUE_SE_MEXERAM: i64 = 200;

/// F1 (plano 47) — uma página da lista de contatos.
///
/// A ordem é a última interação, da mais nova para a mais antiga, com o id de
/// desempate. O cursor aponta o último da página anterior; a última página
/// traz também quem recebeu mensagem desde o começo da rolagem (ver
/// [`CursorDaLista`]). Sem cursor, é a primeira página — a resposta de sempre.
#[tracing::instrument(skip_all, fields(pagina = cursor.is_some(), qtd = tracing::field::Empty))]
pub async fn listar_pagina(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    busca: Option<&str>,
    limite: i64,
    cursor: Option<&CursorDaLista>,
) -> Result<PaginaDeContatos, DbError> {
    ctx.exigir_qualquer(&["clientes:read", "atendimentos:read", "tenant:admin"])?;
    let total: i64 = sqlx::query_scalar(concat!(
        "SELECT COUNT(*) FROM oraculo_contato c WHERE ",
        filtro_da_busca!()
    ))
    .bind(ctx.tenant_id)
    .bind(busca)
    .fetch_one(&mut **tx)
    .await?;

    let inicio = match cursor {
        Some(c) => c.inicio_micros,
        None => {
            let agora: DateTime<Utc> = sqlx::query_scalar("SELECT NOW()")
                .fetch_one(&mut **tx)
                .await?;
            agora.timestamp_micros() - FOLGA_DO_INICIO_SEGUNDOS * 1_000_000
        }
    };
    let instante = |micros: i64| DateTime::<Utc>::from_timestamp_micros(micros);
    let depois_de = cursor.map(|c| (instante(c.interacao_micros), c.contato_id));

    // Um a mais que o pedido: é ele que diz se há outra página.
    let mut itens = linhas_da_lista(tx, ctx, busca, limite + 1, depois_de, None, None).await?;
    let ha_mais = itens.len() as i64 > limite;
    itens.truncate(limite.max(0) as usize);
    let proximo = itens.last().filter(|_| ha_mais).map(|u| CursorDaLista {
        interacao_micros: u.ultima_interacao.timestamp_micros(),
        contato_id: u.id,
        inicio_micros: inicio,
    });
    if proximo.is_none() && cursor.is_some() {
        let vistos: std::collections::HashSet<i32> = itens.iter().map(|c| c.id).collect();
        let mexidos = linhas_da_lista(
            tx,
            ctx,
            busca,
            TETO_DOS_QUE_SE_MEXERAM,
            None,
            instante(inicio),
            None,
        )
        .await?;
        itens.extend(mexidos.into_iter().filter(|c| !vistos.contains(&c.id)));
    }
    tracing::Span::current().record("qtd", itens.len());
    Ok(PaginaDeContatos {
        itens,
        proximo,
        total,
    })
}

/// Um contato só, com tudo o que a lista mostra dele: é o que a edição lê antes
/// de abrir. `None` = não existe neste tenant (ou foi excluído).
#[tracing::instrument(skip_all, fields(contato_id = contato_id))]
pub async fn obter_da_lista(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    contato_id: i32,
) -> Result<Option<ContatoDaLista>, DbError> {
    ctx.exigir_qualquer(&["clientes:read", "atendimentos:read", "tenant:admin"])?;
    let mut itens = linhas_da_lista(tx, ctx, None, 1, None, None, Some(contato_id)).await?;
    Ok(itens.pop())
}

/// As linhas da lista, na ordem da tela. `depois_de` continua de uma posição;
/// `desde` traz só quem interagiu a partir daquele instante; `so_este`, um contato.
async fn linhas_da_lista(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    busca: Option<&str>,
    limite: i64,
    depois_de: Option<(Option<DateTime<Utc>>, i32)>,
    desde: Option<DateTime<Utc>>,
    so_este: Option<i32>,
) -> Result<Vec<ContatoDaLista>, DbError> {
    // `$2 IS NULL` no mesmo statement em vez de dois SQLs: a diferença é um
    // filtro, não uma consulta diferente.
    //
    // Inativos aparecem (com o selo, e podem ser reativados); excluídos não
    // aparecem nunca — seguem no banco só para a auditoria.
    //
    // F6: o filtro é o `filtro_da_busca!`, o mesmo do lote de IA — o que a
    // tela mostra é exatamente o que "todos desta busca" alcança.
    //
    // F4: a miniatura é a última imagem que o próprio contato mandou, já
    // no R2 e não purgada, numa conversa não excluída de fluxo que quem
    // lista pode ver (sem fluxo atribuído = visível, como no quadro). Usa
    // a miniatura JPEG da F5 quando existe: a lista mostra 40x40 e não
    // precisa da foto inteira.
    // Quem só tem `clientes:read` vê a lista sem miniatura: a imagem é
    // conteúdo de conversa, não cadastro.
    let pode_ver_conversas =
        ctx.has_permission("atendimentos:read") || ctx.has_permission("tenant:admin");
    let todos_os_fluxos = ctx.has_permission("tenant:admin") || ctx.has_permission("kanban:admin");
    let sql = concat!(
        "SELECT c.id, c.tenant_id, c.telefone, c.nome_contato, c.slug, c.email,
                  c.nome_perfil_whatsapp, c.data_cadastro, c.ultima_interacao,
                  c.ativo, c.metadados, c.foto_perfil, c.foto_perfil_url_origem,
                  c.cargo, c.segmento, c.observacoes,
                  c.foto_verificada_em, c.ia_ativa, mi.miniatura_chave, ",
        crate::contato_na_lista_branca!(),
        " AS na_lista_branca, c.origem, c.setor, ",
        crate::emails_do_contato!(),
        " AS emails, ",
        crate::numeros_do_contato!(),
        " AS numeros, ",
        crate::empresas_do_contato!(),
        " AS empresas
           FROM oraculo_contato c
           LEFT JOIN LATERAL (
               SELECT COALESCE(m.arquivo_miniatura, m.arquivo_midia) AS miniatura_chave
                 FROM oraculo_mensagem m
                 JOIN oraculo_atendimento a
                   ON a.id = m.atendimento_id AND a.tenant_id = m.tenant_id
                WHERE $4
                  AND m.tenant_id = c.tenant_id
                  AND a.contato_id = c.id
                  AND a.excluido_em IS NULL
                  AND m.tipo = 'imagem'
                  AND m.remetente NOT IN ('atendente', 'bot')
                  AND m.arquivo_midia IS NOT NULL
                  AND m.midia_purgada_em IS NULL
                  AND ($5 OR a.fluxo_atendimento_id IS NULL
                       OR a.fluxo_atendimento_id = ANY($6::int[]))
                ORDER BY m.timestamp DESC, m.id DESC
                LIMIT 1
           ) mi ON TRUE
           WHERE ",
        filtro_da_busca!(),
        "
             AND ($7::timestamptz IS NULL OR (c.ultima_interacao, c.id) < ($7, $8))
             AND ($9::timestamptz IS NULL OR c.ultima_interacao >= $9)
             AND ($10::int IS NULL OR c.id = $10)
           ORDER BY c.ultima_interacao DESC, c.id DESC
           LIMIT $3"
    );
    let (posicao, posicao_id) = depois_de.unwrap_or((None, 0));
    Ok(sqlx::query_as::<_, ContatoDaLista>(sql)
        .bind(ctx.tenant_id)
        .bind(busca)
        .bind(limite)
        .bind(pode_ver_conversas)
        .bind(todos_os_fluxos)
        .bind(&ctx.flow_permissions)
        .bind(posicao)
        .bind(posicao_id)
        .bind(desde)
        .bind(so_este)
        .fetch_all(&mut **tx)
        .await?)
}

/// F6 — teto de contatos alterados por lote. Acima disso nada muda e a tela
/// pede para refinar a busca: mantém a transação curta e a auditoria (que
/// leva os ids) com tamanho limitado.
pub const TETO_IA_EM_LOTE: i64 = 5_000;

/// F6 — as contagens do lote para um alvo (`habilitado`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct ContagemIaLote {
    /// Ativos (não excluídos) que casam com a busca.
    pub total_no_filtro: i64,
    /// Ativos que ainda não estão no estado pedido: são os que mudam.
    pub a_alterar: i64,
    /// Ativos que já estão no estado pedido: não são tocados.
    pub ja_no_estado: i64,
    /// Inativos que casam com a busca: ficam fora do lote.
    pub ignorados_inativos: i64,
    /// A1 (plano 44) — ativos na lista branca: casam com a busca mas ficam
    /// fora do lote, e o `ia_ativa` guardado deles não muda (A-D3).
    ///
    /// As contagens são disjuntas, nesta precedência: inativo →
    /// `ignorados_inativos`; ativo na lista → `na_lista_branca`; demais
    /// ativos → `a_alterar` ou `ja_no_estado`. Assim
    /// `total_no_filtro = a_alterar + ja_no_estado + na_lista_branca`.
    pub na_lista_branca: i64,
}

/// F6 — o que aconteceu com o pedido de lote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesfechoIaLote {
    /// Só contou (primeiro passo da confirmação).
    Simulado(ContagemIaLote),
    /// Alterou o banco. `alterados` são os ids que mudaram (pode ser vazio).
    Aplicado {
        contagem: ContagemIaLote,
        alterados: Vec<i32>,
    },
    /// A contagem mudou entre a simulação e a confirmação: nada foi alterado.
    Divergente(ContagemIaLote),
    /// Mais contatos a alterar do que o teto: nada foi alterado.
    AcimaDoTeto(ContagemIaLote),
}

/// F6 — liga ou desliga a IA de todos os contatos que casam com a busca.
///
/// Numa transação só (a do chamador): trava consultiva por tenant, recontagem,
/// teto e `UPDATE` único. Ou altera todos, ou nenhum. Dois lotes do mesmo
/// tenant não se intercalam (`pg_advisory_xact_lock`, liberada no fim da
/// transação).
///
/// - `simulacao`: só conta, não altera nada;
/// - `esperado`: o `a_alterar` que a pessoa viu e confirmou. Se a recontagem
///   der outro número, nada muda ([`DesfechoIaLote::Divergente`]);
/// - `teto`: injetável para o teste não criar 5 mil linhas
///   (produção usa [`TETO_IA_EM_LOTE`]).
///
/// Inativos ficam fora e são contados; quem já está no estado pedido não é
/// reescrito. Não toca `bot_pode_atender`: ligar a IA não religa conversa
/// assumida por humano.
#[tracing::instrument(skip_all, fields(habilitado = alvo, simulacao = simulacao))]
#[allow(clippy::too_many_arguments)]
pub async fn ia_em_lote(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    busca: Option<&str>,
    alvo: bool,
    simulacao: bool,
    esperado: Option<i64>,
    teto: i64,
) -> Result<DesfechoIaLote, DbError> {
    ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;

    // A trava vem antes da contagem: a contagem que decide é a que vale até o
    // UPDATE, sem outro lote do mesmo tenant entre as duas.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('ia_lote:' || $1::text))")
        .bind(ctx.tenant_id)
        .execute(&mut **tx)
        .await?;

    // A1 (plano 44): quem está na lista branca casa com a busca, mas fica
    // fora do lote e é contado à parte (`na_lista`).
    let sql = concat!(
        "SELECT COUNT(*) FILTER (WHERE ativo) AS total_no_filtro,
                COUNT(*) FILTER (WHERE ativo AND NOT na_lista AND ia_ativa <> $3) AS a_alterar,
                COUNT(*) FILTER (WHERE ativo AND NOT na_lista AND ia_ativa = $3) AS ja_no_estado,
                COUNT(*) FILTER (WHERE NOT ativo) AS ignorados_inativos,
                COUNT(*) FILTER (WHERE ativo AND na_lista) AS na_lista_branca
           FROM (SELECT c.ativo, c.ia_ativa, ",
        crate::contato_na_lista_branca!(),
        " AS na_lista
                   FROM oraculo_contato c
                  WHERE ",
        filtro_da_busca!(),
        ") t"
    );
    let (total_no_filtro, a_alterar, ja_no_estado, ignorados_inativos, na_lista_branca) =
        sqlx::query_as::<_, (i64, i64, i64, i64, i64)>(sql)
            .bind(ctx.tenant_id)
            .bind(busca)
            .bind(alvo)
            .fetch_one(&mut **tx)
            .await?;
    let contagem = ContagemIaLote {
        total_no_filtro,
        a_alterar,
        ja_no_estado,
        ignorados_inativos,
        na_lista_branca,
    };

    if contagem.a_alterar > teto {
        return Ok(DesfechoIaLote::AcimaDoTeto(contagem));
    }
    if simulacao {
        return Ok(DesfechoIaLote::Simulado(contagem));
    }
    if esperado != Some(contagem.a_alterar) {
        return Ok(DesfechoIaLote::Divergente(contagem));
    }

    let sql = concat!(
        "UPDATE oraculo_contato c SET ia_ativa = $3
          WHERE ",
        filtro_da_busca!(),
        " AND c.ativo AND c.ia_ativa <> $3 AND NOT ",
        crate::contato_na_lista_branca!(),
        "
      RETURNING id"
    );
    let mut alterados: Vec<i32> = sqlx::query_scalar::<_, i32>(sql)
        .bind(ctx.tenant_id)
        .bind(busca)
        .bind(alvo)
        .fetch_all(&mut **tx)
        .await?;
    alterados.sort_unstable();
    Ok(DesfechoIaLote::Aplicado {
        contagem,
        alterados,
    })
}

/// F2 — liga ou desliga a IA de um contato.
///
/// `false` quando o contato não existe, está excluído ou é de outro tenant: a
/// RLS e o `tenant_id` explícito fazem os três casos responderem igual, e quem
/// chama não descobre se o id existe em outro tenant. Contato inativo pode ter
/// a IA alterada (o interruptor individual mexe nele; o lote, não).
///
/// Não toca `bot_pode_atender` de conversa nenhuma: ligar a IA do contato não
/// religa a conversa que um humano assumiu (decisão 12 / D3).
#[tracing::instrument(skip_all, fields(contato_id = id, habilitado = habilitado))]
pub async fn definir_ia(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    id: i32,
    habilitado: bool,
) -> Result<bool, DbError> {
    ctx.exigir_qualquer(&["clientes:write", "tenant:admin"])?;
    let afetadas = sqlx::query(
        "UPDATE oraculo_contato SET ia_ativa = $3
          WHERE tenant_id = $1 AND id = $2 AND excluido_em IS NULL",
    )
    .bind(ctx.tenant_id)
    .bind(id)
    .bind(habilitado)
    .execute(&mut **tx)
    .await?
    .rows_affected();
    Ok(afetadas > 0)
}

/// F2 — a IA responde a este contato? Lido a cada mensagem pela resolução do
/// contexto do bot (sem cache: o interruptor e o lote valem na próxima
/// mensagem). `None` quando o contato não existe no tenant.
#[tracing::instrument(skip_all, fields(contato_id = id))]
pub async fn ia_ativa_do_contato(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    id: i32,
) -> Result<Option<bool>, DbError> {
    let valor = sqlx::query_scalar::<_, bool>(
        "SELECT ia_ativa FROM oraculo_contato WHERE tenant_id = $1 AND id = $2",
    )
    .bind(ctx.tenant_id)
    .bind(id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(valor)
}

/// P8 — nome de perfil vindo do evento `CONTACTS` do provedor.
///
/// **Só atualiza quem já existe.** O evento pode trazer a agenda inteira do
/// aparelho, e criar contato a partir dele encheria a base de gente que nunca
/// escreveu para o tenant — com todo o custo de LGPD que isso implica.
///
/// Campo vazio não apaga o que está gravado: o provedor manda o que tem, e uma
/// atualização parcial não pode zerar o nome que alguém digitou à mão.
///
/// P6 — a foto não passa mais por aqui: a URL do CDN do WhatsApp expira em
/// horas e carrega token. Quem chama usa o `contato_id` devolvido para pedir a
/// sincronização da foto no R2 (`contato.foto.sincronizar`).
///
/// F3 (plano 47) — nome que chega por um número que não é o principal fica
/// guardado no número, sem mudar o do contato.
///
/// `None` no retorno = ninguém com esse telefone no tenant, que é o caso comum
/// e não é erro.
#[tracing::instrument(skip_all)]
pub async fn atualizar_perfil_whatsapp(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    telefone: &str,
    nome_perfil: Option<&str>,
) -> Result<Option<i32>, DbError> {
    let Some(numero) = contato_numeros::achar(tx, ctx, telefone, None).await? else {
        return Ok(None);
    };
    let nome = nome_perfil.map(str::trim).unwrap_or_default();
    if !nome.is_empty() {
        match numero.numero_id {
            Some(id) if !numero.principal => {
                contato_numeros::registrar_nome_de_perfil(tx, ctx, id, nome).await?;
            }
            _ => {
                sqlx::query(
                    "UPDATE oraculo_contato SET nome_perfil_whatsapp = LEFT($3, 100)
                      WHERE tenant_id = $1 AND id = $2",
                )
                .bind(ctx.tenant_id)
                .bind(numero.contato_id)
                .bind(nome)
                .execute(&mut **tx)
                .await?;
            }
        }
    }
    Ok(Some(numero.contato_id))
}

/// P15 — o que a análise encontrou e pode ir para o cadastro do contato.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ValoresDoContato {
    pub nome: Option<String>,
    pub email: Option<String>,
    /// Os demais tipos (cidade, documento, empresa…), um valor por tipo.
    pub extras: serde_json::Map<String, serde_json::Value>,
}

/// Nome aceitável para o cadastro: 2 a 100 caracteres, sem dígito.
fn nome_valido(v: &str) -> bool {
    let n = v.chars().count();
    (2..=100).contains(&n) && !v.chars().any(|c| c.is_ascii_digit())
}

/// E-mail com a forma mínima de um e-mail: uma `@`, os dois lados preenchidos,
/// ponto no domínio, sem espaço, até 254 caracteres.
fn email_valido(v: &str) -> bool {
    if v.len() > 254 || v.contains(char::is_whitespace) {
        return false;
    }
    let mut partes = v.split('@');
    match (partes.next(), partes.next(), partes.next()) {
        (Some(local), Some(dominio), None) => {
            !local.is_empty()
                && dominio.contains('.')
                && !dominio.starts_with('.')
                && !dominio.ends_with('.')
        }
        _ => false,
    }
}

/// P15 — regra pura: das entidades da análise, o que pode entrar no cadastro.
///
/// Só confiança >= `piso`, um valor por tipo (o mais confiante), e nome e
/// e-mail só com formato válido. Os tipos que não são nome nem e-mail vão para
/// `extras` — o cadastro não tem coluna para eles, e o `metadados` guarda.
pub fn valores_para_o_contato(entidades: &[(String, String, f64)], piso: f64) -> ValoresDoContato {
    let mut melhor: std::collections::BTreeMap<String, (String, f64)> = Default::default();
    for (tipo, valor, confianca) in entidades {
        let valor = valor.trim();
        if *confianca < piso || valor.is_empty() {
            continue;
        }
        let tipo = match tipo.trim().to_lowercase().as_str() {
            "nome" | "name" | "pessoa" | "person" => "nome".to_string(),
            "email" | "e-mail" | "e_mail" => "email".to_string(),
            outro => outro.to_string(),
        };
        let entra = melhor.get(&tipo).is_none_or(|(_, c)| confianca > c);
        if entra {
            melhor.insert(tipo, (valor.to_string(), *confianca));
        }
    }

    let mut saida = ValoresDoContato::default();
    for (tipo, (valor, _)) in melhor {
        match tipo.as_str() {
            "nome" if nome_valido(&valor) => saida.nome = Some(valor),
            "email" if email_valido(&valor) => saida.email = Some(valor.to_lowercase()),
            "nome" | "email" => {}
            _ => {
                saida.extras.insert(tipo, serde_json::Value::String(valor));
            }
        }
    }
    saida
}

/// P15 — completa o cadastro do contato do atendimento, **só no que está vazio**.
///
/// O cliente que diz "meu nome é João" na conversa não pode renomear o cadastro
/// que o operador corrigiu ontem. Os extras entram em `metadados.entidades`
/// somando às chaves que já existem, nunca substituindo — o que já estava lá
/// ganha (`jsonb ||` dá precedência ao lado direito).
///
/// Devolve os NOMES dos campos preenchidos, nunca os valores.
#[tracing::instrument(skip_all, fields(atendimento_id = atendimento_id))]
pub async fn enriquecer_contato_do_atendimento(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    atendimento_id: i32,
    valores: &ValoresDoContato,
) -> Result<(i32, Vec<String>), DbError> {
    ctx.exigir_qualquer(&["atendimentos:write", "tenant:admin"])?;
    let atual = sqlx::query_as::<_, (i32, Option<String>, Option<String>)>(
        r#"SELECT c.id, c.nome_contato, c.email
             FROM oraculo_atendimento a
             JOIN oraculo_contato c ON c.id = a.contato_id AND c.tenant_id = a.tenant_id
                                   AND c.excluido_em IS NULL
            WHERE a.tenant_id = $1 AND a.id = $2
              FOR UPDATE OF c"#,
    )
    .bind(ctx.tenant_id)
    .bind(atendimento_id)
    .fetch_optional(&mut **tx)
    .await?;
    let Some((contato_id, nome_atual, email_atual)) = atual else {
        return Ok((0, Vec::new()));
    };
    let vazio = |v: &Option<String>| v.as_deref().map(str::trim).unwrap_or("").is_empty();

    let novo_nome = valores.nome.as_deref().filter(|_| vazio(&nome_atual));
    let novo_email = valores.email.as_deref().filter(|_| vazio(&email_atual));
    let extras = serde_json::Value::Object(valores.extras.clone());

    let mut campos = Vec::new();
    if novo_nome.is_some() {
        campos.push("nome_contato".to_string());
    }
    if novo_email.is_some() {
        campos.push("email".to_string());
    }
    if !valores.extras.is_empty() {
        campos.push("metadados.entidades".to_string());
    }
    if campos.is_empty() {
        return Ok((contato_id, campos));
    }

    sqlx::query(
        r#"UPDATE oraculo_contato
              SET nome_contato = COALESCE($3, nome_contato),
                  email = COALESCE($4, email),
                  metadados = jsonb_set(
                      COALESCE(metadados, '{}'::jsonb),
                      '{entidades}',
                      $5::jsonb || COALESCE(metadados->'entidades', '{}'::jsonb)
                  )
            WHERE tenant_id = $1 AND id = $2"#,
    )
    .bind(ctx.tenant_id)
    .bind(contato_id)
    .bind(novo_nome)
    .bind(novo_email)
    .bind(extras)
    .execute(&mut **tx)
    .await
    .map_err(DbError::from_sqlx_unique)?;
    Ok((contato_id, campos))
}

/// P15 — o que a IA já guardou do contato, para a ficha mostrar.
#[tracing::instrument(skip_all, fields(atendimento_id = atendimento_id))]
pub async fn entidades_do_contato(
    tx: &mut Transaction<'_, Postgres>,
    ctx: &RequestContext,
    atendimento_id: i32,
) -> Result<serde_json::Value, DbError> {
    let row = sqlx::query_as::<_, (Option<serde_json::Value>,)>(
        r#"SELECT c.metadados->'entidades'
             FROM oraculo_atendimento a
             JOIN oraculo_contato c ON c.id = a.contato_id AND c.tenant_id = a.tenant_id
            WHERE a.tenant_id = $1 AND a.id = $2"#,
    )
    .bind(ctx.tenant_id)
    .bind(atendimento_id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(row
        .and_then(|(v,)| v)
        .filter(|v| v.is_object())
        .unwrap_or_else(|| serde_json::json!({})))
}

#[cfg(test)]
mod testes_p15 {
    use super::*;

    fn e(tipo: &str, valor: &str, c: f64) -> (String, String, f64) {
        (tipo.into(), valor.into(), c)
    }

    #[test]
    fn nome_e_email_validos_entram() {
        let v = valores_para_o_contato(
            &[
                e("nome", "João Silva", 0.9),
                e("email", "Joao@Exemplo.com", 0.95),
            ],
            0.8,
        );
        assert_eq!(v.nome.as_deref(), Some("João Silva"));
        assert_eq!(v.email.as_deref(), Some("joao@exemplo.com"));
    }

    #[test]
    fn abaixo_do_piso_nao_entra() {
        let v = valores_para_o_contato(&[e("email", "a@b.com", 0.5)], 0.8);
        assert_eq!(v, ValoresDoContato::default());
    }

    #[test]
    fn email_sem_formato_e_nome_com_digito_ficam_de_fora() {
        let v = valores_para_o_contato(
            &[
                e("email", "joao arroba exemplo", 0.99),
                e("nome", "Cliente 123", 0.99),
            ],
            0.8,
        );
        assert!(v.email.is_none());
        assert!(v.nome.is_none());
        assert!(v.extras.is_empty());
    }

    #[test]
    fn o_mais_confiante_de_cada_tipo_ganha() {
        let v = valores_para_o_contato(
            &[e("email", "a@b.com", 0.85), e("email", "c@d.com", 0.97)],
            0.8,
        );
        assert_eq!(v.email.as_deref(), Some("c@d.com"));
    }

    #[test]
    fn outros_tipos_vao_para_os_extras() {
        let v = valores_para_o_contato(&[e("cidade", "Recife", 0.9)], 0.8);
        assert_eq!(
            v.extras.get("cidade").and_then(|x| x.as_str()),
            Some("Recife")
        );
    }

    #[test]
    fn sinonimos_de_nome_e_email() {
        let v = valores_para_o_contato(
            &[
                e("PERSON", "Ana Lima", 0.9),
                e("e-mail", "ana@x.com.br", 0.9),
            ],
            0.8,
        );
        assert_eq!(v.nome.as_deref(), Some("Ana Lima"));
        assert_eq!(v.email.as_deref(), Some("ana@x.com.br"));
    }
}

#[cfg(test)]
mod testes_campos_alterados {
    use super::*;

    fn contato() -> Contato {
        Contato {
            id: 1,
            tenant_id: Uuid::nil(),
            telefone: Some("5511999998888".into()),
            nome_contato: Some("Ana".into()),
            slug: "ana".into(),
            email: None,
            nome_perfil_whatsapp: None,
            data_cadastro: Utc::now(),
            ultima_interacao: Utc::now(),
            ativo: true,
            metadados: serde_json::json!({}),
            foto_perfil: None,
            foto_perfil_url_origem: None,
            cargo: Some("Compras".into()),
            segmento: None,
            observacoes: None,
        }
    }

    #[test]
    fn so_lista_o_que_mudou_de_fato() {
        // A tela manda o formulário inteiro: igual ao que estava não conta, e
        // vazio contra nulo também não.
        let edicao = EdicaoContato {
            nome_contato: Some("Ana".into()),
            email: Some("ana@exemplo.com".into()),
            telefone: None,
            cargo: Some(String::new()),
            setor: Some("Financeiro".into()),
            segmento: Some(String::new()),
            observacoes: Some("prefere e-mail".into()),
        };
        assert_eq!(
            campos_alterados(&contato(), &None, &edicao),
            vec!["email", "cargo", "setor", "observacoes"]
        );
    }

    #[test]
    fn campo_ausente_nao_e_mudanca() {
        assert!(campos_alterados(&contato(), &None, &EdicaoContato::default()).is_empty());
    }
}
