//! Adapter concreto do domínio Cliente: reusa PostgresContatoRepository de
//! infrastructure_postgres e encapsula a transação. O SQL não muda.

use async_trait::async_trait;
use sqlx::PgPool;

use domain_contatos::cursor::CursorDaLista;
use infrastructure_postgres::clientes::contato_emails::{
    self, DesfechoEmail, EdicaoEmail, EmailDoContato,
};
use infrastructure_postgres::clientes::contato_numeros::{self, DesfechoNumero, NumeroDoContato};
use infrastructure_postgres::clientes::contatos::{
    Contato, ContatoDaLista, ContatoRepository, DesfechoIaLote, EdicaoContato, PaginaDeContatos,
    PostgresContatoRepository,
};
use infrastructure_postgres::{run_in_tenant_transaction, DbError, RequestContext};

use crate::ports::{ClienteStore, DesfechoEdicaoContato};

/// Implementação Postgres da port Cliente.
#[derive(Clone)]
pub struct PgClienteStore {
    pub pool: PgPool,
}

impl PgClienteStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ClienteStore for PgClienteStore {
    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
    async fn listar_clientes(
        &self,
        ctx: &RequestContext,
        busca: String,
        incluir_inativos: bool,
        limite: i64,
    ) -> Result<Vec<infrastructure_postgres::clientes::clientes::ClienteResumo>, DbError> {
        let ctx = ctx.clone();
        let limite = limite.clamp(1, 200);
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let itens = infrastructure_postgres::clientes::clientes::listar_clientes(
                &mut tx,
                &ctx,
                busca.trim(),
                incluir_inativos,
                limite,
            )
            .await?;
            Ok((itens, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
    async fn preencher_cep_vazio(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        cep: String,
    ) -> Result<Option<i32>, DbError> {
        use infrastructure_postgres::clientes::clientes as repo;
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let id = repo::preencher_cep_vazio(&mut tx, &ctx, atendimento_id, &cep).await?;
            Ok((id, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
    async fn preencher_email_vazio(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        email: String,
    ) -> Result<Option<i32>, DbError> {
        use infrastructure_postgres::clientes::clientes as repo;
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let id = repo::preencher_email_vazio(&mut tx, &ctx, atendimento_id, &email).await?;
            Ok((id, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
    async fn preencher_enderecos_vazios(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        mensagens_ids: Vec<i32>,
        candidatos: Vec<(&'static str, String)>,
    ) -> Result<Vec<&'static str>, DbError> {
        use infrastructure_postgres::clientes::clientes as repo;
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let colunas = repo::preencher_enderecos_vazios(
                &mut tx,
                &ctx,
                atendimento_id,
                &mensagens_ids,
                &candidatos,
            )
            .await?;
            Ok((colunas, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
    async fn criar_cliente(
        &self,
        ctx: &RequestContext,
        dados: infrastructure_postgres::clientes::clientes::DadosCliente,
    ) -> Result<infrastructure_postgres::clientes::clientes::ClienteResumo, DbError> {
        use infrastructure_postgres::clientes::clientes as repo;
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let id = repo::criar_cliente(&mut tx, &ctx, &dados).await?;
            let criado = repo::buscar_cliente(&mut tx, &ctx, id)
                .await?
                .ok_or(DbError::NotFound)?;
            Ok((criado, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, id = id))]
    async fn buscar_cliente(
        &self,
        ctx: &RequestContext,
        id: i32,
    ) -> Result<Option<infrastructure_postgres::clientes::clientes::ClienteResumo>, DbError> {
        use infrastructure_postgres::clientes::clientes as repo;
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let cliente = repo::buscar_cliente(&mut tx, &ctx, id).await?;
            Ok((cliente, tx))
        })
        .await
    }

    async fn atualizar_cliente(
        &self,
        ctx: &RequestContext,
        id: i32,
        dados: infrastructure_postgres::clientes::clientes::DadosCliente,
    ) -> Result<Option<Vec<String>>, DbError> {
        use infrastructure_postgres::clientes::clientes as repo;
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let Some(antes) = repo::buscar_cliente(&mut tx, &ctx, id).await? else {
                return Ok((None, tx));
            };
            let campos: Vec<String> = repo::campos_alterados(&antes, &dados)
                .into_iter()
                .map(str::to_string)
                .collect();
            if !campos.is_empty() {
                repo::atualizar_cliente(&mut tx, &ctx, id, &dados).await?;
            }
            Ok((Some(campos), tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, id = id))]
    async fn definir_cliente_ativo(
        &self,
        ctx: &RequestContext,
        id: i32,
        ativo: bool,
    ) -> Result<bool, DbError> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let feito = infrastructure_postgres::clientes::clientes::definir_cliente_ativo(
                &mut tx, &ctx, id, ativo,
            )
            .await?;
            Ok((feito, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, cliente_id = cliente_id))]
    async fn contatos_do_cliente(
        &self,
        ctx: &RequestContext,
        cliente_id: i32,
    ) -> Result<Vec<infrastructure_postgres::clientes::clientes::ContatoVinculado>, DbError> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let itens = infrastructure_postgres::clientes::clientes::contatos_do_cliente(
                &mut tx, &ctx, cliente_id,
            )
            .await?;
            Ok((itens, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, contato_id = contato_id))]
    async fn empresas_do_contato(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
    ) -> Result<Vec<infrastructure_postgres::clientes::clientes::EmpresaDoContato>, DbError> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let itens = infrastructure_postgres::clientes::clientes::empresas_do_contato(
                &mut tx, &ctx, contato_id,
            )
            .await?;
            Ok((itens, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, cliente_id = cliente_id, contato_id = contato_id))]
    async fn definir_empresa_principal(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
        cliente_id: i32,
    ) -> Result<Option<Vec<infrastructure_postgres::clientes::clientes::EmpresaDoContato>>, DbError>
    {
        use infrastructure_postgres::clientes::clientes as repo;
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            if !repo::definir_empresa_principal(&mut tx, &ctx, contato_id, cliente_id).await? {
                return Ok((None, tx));
            }
            let itens = repo::empresas_do_contato(&mut tx, &ctx, contato_id).await?;
            Ok((Some(itens), tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, cliente_id = cliente_id, contato_id = contato_id))]
    async fn vincular_contato_cliente(
        &self,
        ctx: &RequestContext,
        cliente_id: i32,
        contato_id: i32,
        vincular: bool,
    ) -> Result<bool, DbError> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let feito = infrastructure_postgres::clientes::clientes::vincular_contato(
                &mut tx, &ctx, cliente_id, contato_id, vincular,
            )
            .await?;
            Ok((feito, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
    async fn salvar_contato(
        &self,
        ctx: &RequestContext,
        telefone: &str,
        nome: Option<String>,
    ) -> Result<Contato, DbError> {
        let repo = PostgresContatoRepository;
        let ctx = ctx.clone();
        let tenant_id = ctx.tenant_id;
        let telefone = telefone.to_string();
        run_in_tenant_transaction(&self.pool, tenant_id, |mut tx| async move {
            let contato = repo
                .salvar(&mut tx, &ctx, &telefone, nome.as_deref())
                .await?;
            Ok((contato, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
    async fn listar_contatos(
        &self,
        ctx: &RequestContext,
        busca: Option<String>,
        limite: i64,
        cursor: Option<CursorDaLista>,
    ) -> Result<PaginaDeContatos, DbError> {
        let ctx = ctx.clone();
        let tenant_id = ctx.tenant_id;
        // Teto defensivo: a lista cresce sem limite com o uso, e um cliente que
        // peça 100 mil linhas derrubaria a tela dele e pesaria no banco.
        let limite = limite.clamp(1, 200);

        run_in_tenant_transaction(&self.pool, tenant_id, |mut tx| async move {
            let pagina = infrastructure_postgres::clientes::contatos::listar_pagina(
                &mut tx,
                &ctx,
                busca.as_deref(),
                limite,
                cursor.as_ref(),
            )
            .await?;
            Ok((pagina, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, contato_id = contato_id))]
    async fn obter_contato_da_lista(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
    ) -> Result<Option<ContatoDaLista>, DbError> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let achado = infrastructure_postgres::clientes::contatos::obter_da_lista(
                &mut tx, &ctx, contato_id,
            )
            .await?;
            Ok((achado, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, contato_id = contato_id))]
    async fn adicionar_email_do_contato(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
        email: String,
        rotulo: String,
        principal: bool,
    ) -> Result<(DesfechoEmail, Vec<EmailDoContato>), DbError> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let desfecho =
                contato_emails::adicionar(&mut tx, &ctx, contato_id, &email, &rotulo, principal)
                    .await?;
            let lista = contato_emails::listar(&mut tx, &ctx, contato_id).await?;
            Ok(((desfecho, lista), tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, contato_id = contato_id, email_id = email_id))]
    async fn atualizar_email_do_contato(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
        email_id: i32,
        edicao: EdicaoEmail,
    ) -> Result<(DesfechoEmail, Vec<EmailDoContato>), DbError> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let desfecho =
                contato_emails::atualizar(&mut tx, &ctx, contato_id, email_id, &edicao).await?;
            let lista = contato_emails::listar(&mut tx, &ctx, contato_id).await?;
            Ok(((desfecho, lista), tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, contato_id = contato_id, email_id = email_id))]
    async fn remover_email_do_contato(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
        email_id: i32,
    ) -> Result<(DesfechoEmail, Vec<EmailDoContato>), DbError> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let desfecho = contato_emails::remover(&mut tx, &ctx, contato_id, email_id).await?;
            let lista = contato_emails::listar(&mut tx, &ctx, contato_id).await?;
            Ok(((desfecho, lista), tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, contato_id = contato_id))]
    async fn adicionar_numero_do_contato(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
        telefone: String,
        rotulo: String,
        principal: bool,
    ) -> Result<(DesfechoNumero, Vec<NumeroDoContato>), DbError> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let desfecho = contato_numeros::adicionar(
                &mut tx, &ctx, contato_id, &telefone, &rotulo, principal,
            )
            .await?;
            let lista = contato_numeros::listar(&mut tx, &ctx, contato_id).await?;
            Ok(((desfecho, lista), tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, contato_id = contato_id, numero_id = numero_id))]
    async fn atualizar_numero_do_contato(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
        numero_id: i32,
        rotulo: Option<String>,
        principal: bool,
    ) -> Result<(DesfechoNumero, Vec<NumeroDoContato>), DbError> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let desfecho = contato_numeros::atualizar(
                &mut tx,
                &ctx,
                contato_id,
                numero_id,
                rotulo.as_deref(),
                principal,
            )
            .await?;
            let lista = contato_numeros::listar(&mut tx, &ctx, contato_id).await?;
            Ok(((desfecho, lista), tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, contato_id = contato_id, numero_id = numero_id))]
    async fn remover_numero_do_contato(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
        numero_id: i32,
    ) -> Result<(DesfechoNumero, Vec<NumeroDoContato>), DbError> {
        let ctx = ctx.clone();
        run_in_tenant_transaction(&self.pool, ctx.tenant_id, |mut tx| async move {
            let desfecho = contato_numeros::remover(&mut tx, &ctx, contato_id, numero_id).await?;
            let lista = contato_numeros::listar(&mut tx, &ctx, contato_id).await?;
            Ok(((desfecho, lista), tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
    async fn criar_contato(
        &self,
        ctx: &RequestContext,
        telefone: String,
        nome: Option<String>,
        email: Option<String>,
        ficha: EdicaoContato,
    ) -> Result<Contato, DbError> {
        let repo = PostgresContatoRepository;
        let ctx = ctx.clone();
        let tenant_id = ctx.tenant_id;
        run_in_tenant_transaction(&self.pool, tenant_id, |mut tx| async move {
            let contato = repo
                .criar_manual(&mut tx, &ctx, &telefone, nome.as_deref(), email.as_deref())
                .await?;
            repo.atualizar(&mut tx, &ctx, contato.id, ficha).await?;
            let contato = repo
                .buscar_por_id(&mut tx, &ctx, contato.id)
                .await?
                .ok_or(DbError::NotFound)?;
            Ok((contato, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, id = id))]
    async fn atualizar_contato(
        &self,
        ctx: &RequestContext,
        id: i32,
        edicao: EdicaoContato,
    ) -> Result<DesfechoEdicaoContato, DbError> {
        let repo = PostgresContatoRepository;
        let ctx = ctx.clone();
        let tenant_id = ctx.tenant_id;
        run_in_tenant_transaction(&self.pool, tenant_id, |mut tx| async move {
            // A contagem e o UPDATE na mesma transação de propósito: é ela que
            // impede duas edições simultâneas de concluírem, as duas, que o
            // contato "ainda não tinha conversa".
            // As travas do número atual e do novo vêm antes: sem elas, a primeira
            // mensagem do número antigo abriria conversa no meio da troca.
            if let Some(novo) = edicao.telefone.clone() {
                infrastructure_postgres::clientes::contato_numeros::travar_dos_contatos(
                    &mut tx,
                    &ctx,
                    &[id],
                    &[novo],
                )
                .await?;
                let atendimentos = repo.contar_atendimentos(&mut tx, &ctx, id).await?;
                if atendimentos > 0 {
                    return Ok((DesfechoEdicaoContato::TelefoneTravado { atendimentos }, tx));
                }
            }

            // Lido antes do UPDATE, na mesma transação: a auditoria diz
            // quais campos mudaram, e a tela manda o formulário inteiro.
            let setor =
                infrastructure_postgres::clientes::contatos::setor_do_contato(&mut tx, &ctx, id)
                    .await?;
            let campos: Vec<String> = repo
                .buscar_por_id(&mut tx, &ctx, id)
                .await?
                .map(|antes| {
                    infrastructure_postgres::clientes::contatos::campos_alterados(
                        &antes, &setor, &edicao,
                    )
                    .into_iter()
                    .map(str::to_string)
                    .collect()
                })
                .unwrap_or_default();
            let achou = repo.atualizar(&mut tx, &ctx, id, edicao).await?;
            let desfecho = if achou {
                DesfechoEdicaoContato::Atualizado { campos }
            } else {
                DesfechoEdicaoContato::NaoEncontrado
            };
            Ok((desfecho, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id, id = id, ativo = ativo))]
    async fn definir_contato_ativo(
        &self,
        ctx: &RequestContext,
        id: i32,
        ativo: bool,
    ) -> Result<bool, DbError> {
        let repo = PostgresContatoRepository;
        let ctx = ctx.clone();
        let tenant_id = ctx.tenant_id;
        run_in_tenant_transaction(&self.pool, tenant_id, |mut tx| async move {
            let achou = repo.desativar(&mut tx, &ctx, id, ativo).await?;
            Ok((achou, tx))
        })
        .await
    }

    #[tracing::instrument(
        skip_all,
        fields(tenant_id = %ctx.tenant_id, id = id, habilitado = habilitado)
    )]
    async fn definir_ia_do_contato(
        &self,
        ctx: &RequestContext,
        id: i32,
        habilitado: bool,
    ) -> Result<bool, DbError> {
        let ctx = ctx.clone();
        let tenant_id = ctx.tenant_id;
        run_in_tenant_transaction(&self.pool, tenant_id, |mut tx| async move {
            let achou = infrastructure_postgres::clientes::contatos::definir_ia(
                &mut tx, &ctx, id, habilitado,
            )
            .await?;
            Ok((achou, tx))
        })
        .await
    }

    async fn definir_lista_branca_do_contato(
        &self,
        ctx: &RequestContext,
        id: i32,
        na_lista: bool,
        simulacao: bool,
    ) -> Result<Option<infrastructure_postgres::integracoes::whitelist::EstadoListaBranca>, DbError>
    {
        let ctx = ctx.clone();
        let tenant_id = ctx.tenant_id;
        run_in_tenant_transaction(&self.pool, tenant_id, |mut tx| async move {
            let estado = infrastructure_postgres::integracoes::whitelist::definir_para_contato(
                &mut tx, &ctx, id, na_lista, simulacao,
            )
            .await?;
            Ok((estado, tx))
        })
        .await
    }

    async fn importar_contatos(
        &self,
        ctx: &RequestContext,
        fonte: infrastructure_postgres::clientes::importacao::FonteDoLote,
        itens: Vec<domain_contatos::ItemDeAgenda>,
        pedido: infrastructure_postgres::clientes::importacao::PedidoDeImportacao,
    ) -> Result<infrastructure_postgres::clientes::importacao::DesfechoImportacao, DbError> {
        let aplicar = |pedido| {
            let (ctx, fonte, itens) = (ctx.clone(), fonte.clone(), itens.clone());
            run_in_tenant_transaction(&self.pool, ctx.tenant_id, move |mut tx| async move {
                let desfecho = infrastructure_postgres::clientes::importacao::aplicar_itens(
                    &mut tx, &ctx, &fonte, &itens, pedido,
                )
                .await?;
                Ok((desfecho, tx))
            })
        };
        match aplicar(pedido).await {
            // Uma mensagem criou um dos números no meio do lote e nada foi
            // gravado. Sem `esperado`, a segunda passada só conta e devolve
            // `Divergente`: a tela mostra a prévia nova.
            Err(e) if e.foi_corrida() && !pedido.simulacao => {
                let recontar = infrastructure_postgres::clientes::importacao::PedidoDeImportacao {
                    esperado: None,
                    ..pedido
                };
                aplicar(recontar).await
            }
            desfecho => desfecho,
        }
    }

    async fn listar_importacoes_de_contatos(
        &self,
        ctx: &RequestContext,
        limite: i64,
    ) -> Result<Vec<infrastructure_postgres::clientes::importacao::ImportacaoResumo>, DbError> {
        let ctx = ctx.clone();
        let tenant_id = ctx.tenant_id;
        run_in_tenant_transaction(&self.pool, tenant_id, |mut tx| async move {
            let itens =
                infrastructure_postgres::clientes::importacao::listar(&mut tx, &ctx, limite)
                    .await?;
            Ok((itens, tx))
        })
        .await
    }

    async fn desfazer_importacao_de_contatos(
        &self,
        ctx: &RequestContext,
        importacao_id: i32,
    ) -> Result<infrastructure_postgres::clientes::importacao::DesfechoDesfazer, DbError> {
        let ctx = ctx.clone();
        let tenant_id = ctx.tenant_id;
        run_in_tenant_transaction(&self.pool, tenant_id, |mut tx| async move {
            let desfecho = infrastructure_postgres::clientes::importacao::desfazer(
                &mut tx,
                &ctx,
                importacao_id,
            )
            .await?;
            Ok((desfecho, tx))
        })
        .await
    }

    async fn estado_da_agenda_das_conexoes(
        &self,
        ctx: &RequestContext,
        id: Option<i32>,
    ) -> Result<Vec<infrastructure_postgres::integracoes::agenda::EstadoDaAgenda>, DbError> {
        let ctx = ctx.clone();
        let tenant_id = ctx.tenant_id;
        run_in_tenant_transaction(&self.pool, tenant_id, |mut tx| async move {
            let itens = infrastructure_postgres::integracoes::agenda::estado_das_conexoes(
                &mut tx, &ctx, id,
            )
            .await?;
            Ok((itens, tx))
        })
        .await
    }

    async fn responder_pergunta_da_agenda(
        &self,
        ctx: &RequestContext,
        instance_id: i32,
        sincronizar: bool,
    ) -> Result<Option<bool>, DbError> {
        let ctx = ctx.clone();
        let tenant_id = ctx.tenant_id;
        run_in_tenant_transaction(&self.pool, tenant_id, |mut tx| async move {
            let r = infrastructure_postgres::integracoes::agenda::responder_pergunta(
                &mut tx,
                &ctx,
                instance_id,
                sincronizar,
            )
            .await?;
            Ok((r, tx))
        })
        .await
    }

    #[tracing::instrument(skip_all, fields(tenant_id = %ctx.tenant_id))]
    async fn definir_ia_em_lote(
        &self,
        ctx: &RequestContext,
        busca: Option<String>,
        habilitado: bool,
        simulacao: bool,
        esperado: Option<i64>,
    ) -> Result<DesfechoIaLote, DbError> {
        let ctx = ctx.clone();
        let tenant_id = ctx.tenant_id;
        run_in_tenant_transaction(&self.pool, tenant_id, |mut tx| async move {
            let desfecho = infrastructure_postgres::clientes::contatos::ia_em_lote(
                &mut tx,
                &ctx,
                busca.as_deref(),
                habilitado,
                simulacao,
                esperado,
                infrastructure_postgres::clientes::contatos::TETO_IA_EM_LOTE,
            )
            .await?;
            Ok((desfecho, tx))
        })
        .await
    }
}
