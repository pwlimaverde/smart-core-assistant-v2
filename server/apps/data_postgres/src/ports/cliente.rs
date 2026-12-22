//! Port (abstração) do domínio Cliente do data_postgres.
//! O handler depende SOMENTE desta trait; a transação vive no adapter (DIP).

use async_trait::async_trait;
use domain_contatos::cursor::CursorDaLista;
use infrastructure_postgres::clientes::contato_emails::{
    DesfechoEmail, EdicaoEmail, EmailDoContato,
};
use infrastructure_postgres::clientes::contato_numeros::{DesfechoNumero, NumeroDoContato};
use infrastructure_postgres::clientes::contatos::{
    Contato, ContatoDaLista, DesfechoIaLote, EdicaoContato, PaginaDeContatos,
};
use infrastructure_postgres::{DbError, RequestContext};

/// Como terminou uma edição de contato.
///
/// Três desfechos e não um `bool` porque "não encontrei" e "não deixo trocar o
/// telefone" pedem respostas diferentes na tela, e `DbError` não tem onde
/// carregar uma regra de negócio — ele fala de banco.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesfechoEdicaoContato {
    /// `campos`: nomes das colunas que a edição mudou de fato — é o que vai
    /// para a auditoria (V1). Nunca o valor.
    Atualizado {
        campos: Vec<String>,
    },
    NaoEncontrado,
    /// O contato já conversou: o número está amarrado a esse histórico.
    TelefoneTravado {
        atendimentos: i64,
    },
}

/// Operações de persistência do domínio Cliente expostas aos handlers RPC.
#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait ClienteStore: Send + Sync {
    /// Cria/atualiza (upsert) um contato pelo telefone. `nome` é owned para
    /// satisfazer o `automock` (lifetime aninhado em `Option<&str>`).
    async fn salvar_contato(
        &self,
        ctx: &RequestContext,
        telefone: &str,
        nome: Option<String>,
    ) -> Result<Contato, DbError>;

    /// Uma página dos contatos do tenant, mais recentes primeiro. `busca` é
    /// owned pelo mesmo motivo de `nome` acima; sem `cursor`, a primeira.
    async fn listar_contatos(
        &self,
        ctx: &RequestContext,
        busca: Option<String>,
        limite: i64,
        cursor: Option<CursorDaLista>,
    ) -> Result<PaginaDeContatos, DbError>;

    /// Um contato só, com os mesmos campos da lista. `None` = não existe aqui.
    async fn obter_contato_da_lista(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
    ) -> Result<Option<ContatoDaLista>, DbError>;

    /// F1 (plano 47) — acrescenta um e-mail ao contato. Devolve o desfecho e
    /// a lista como ficou.
    async fn adicionar_email_do_contato(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
        email: String,
        rotulo: String,
        principal: bool,
    ) -> Result<(DesfechoEmail, Vec<EmailDoContato>), DbError>;

    /// F1 — corrige endereço ou rótulo, ou torna principal.
    async fn atualizar_email_do_contato(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
        email_id: i32,
        edicao: EdicaoEmail,
    ) -> Result<(DesfechoEmail, Vec<EmailDoContato>), DbError>;

    /// F1 — remove um e-mail; o principal removido promove o seguinte.
    async fn remover_email_do_contato(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
        email_id: i32,
    ) -> Result<(DesfechoEmail, Vec<EmailDoContato>), DbError>;

    /// F4 (plano 47) — acrescenta um número ao contato. Devolve o desfecho e a
    /// lista como ficou.
    async fn adicionar_numero_do_contato(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
        telefone: String,
        rotulo: String,
        principal: bool,
    ) -> Result<(DesfechoNumero, Vec<NumeroDoContato>), DbError>;

    /// F4 — troca o rótulo ou torna o número o principal.
    async fn atualizar_numero_do_contato(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
        numero_id: i32,
        rotulo: Option<String>,
        principal: bool,
    ) -> Result<(DesfechoNumero, Vec<NumeroDoContato>), DbError>;

    /// F4 — remove um número sem conversa.
    async fn remover_numero_do_contato(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
        numero_id: i32,
    ) -> Result<(DesfechoNumero, Vec<NumeroDoContato>), DbError>;

    /// Cadastra um contato antes de qualquer mensagem (C4).
    ///
    /// Telefone repetido volta como `DbError::UniqueViolation`: cadastrar por
    /// engano o número de outra pessoa e receber a ficha dela em silêncio é
    /// pior que a recusa. `ficha` leva cargo, setor, segmento e observações,
    /// gravados na mesma transação.
    async fn criar_contato(
        &self,
        ctx: &RequestContext,
        telefone: String,
        nome: Option<String>,
        email: Option<String>,
        ficha: EdicaoContato,
    ) -> Result<Contato, DbError>;

    /// Edita o cadastro.
    ///
    /// A troca de telefone é conferida aqui dentro, na mesma transação em que
    /// se conta o histórico: fora dela, duas requisições simultâneas veriam
    /// "nenhum atendimento" e uma delas mudaria o número de um contato que já
    /// tinha conversa.
    async fn atualizar_contato(
        &self,
        ctx: &RequestContext,
        id: i32,
        edicao: EdicaoContato,
    ) -> Result<DesfechoEdicaoContato, DbError>;

    /// B10 (N11 E5) — clientes do tenant, ativos primeiro.
    async fn listar_clientes(
        &self,
        ctx: &RequestContext,
        busca: String,
        incluir_inativos: bool,
        limite: i64,
    ) -> Result<Vec<infrastructure_postgres::clientes::clientes::ClienteResumo>, DbError>;

    /// B10 — cadastra um cliente.
    async fn criar_cliente(
        &self,
        ctx: &RequestContext,
        dados: infrastructure_postgres::clientes::clientes::DadosCliente,
    ) -> Result<infrastructure_postgres::clientes::clientes::ClienteResumo, DbError>;

    /// B10 — edita; devolve os **campos** alterados (`None` = não encontrado).
    async fn atualizar_cliente(
        &self,
        ctx: &RequestContext,
        id: i32,
        dados: infrastructure_postgres::clientes::clientes::DadosCliente,
    ) -> Result<Option<Vec<String>>, DbError>;

    /// Lê um cliente por id, com todos os dados, para a ficha editar.
    async fn buscar_cliente(
        &self,
        ctx: &RequestContext,
        id: i32,
    ) -> Result<Option<infrastructure_postgres::clientes::clientes::ClienteResumo>, DbError>;

    /// V3 — preenche o CEP do cliente vinculado ao atendimento, se estiver vazio.
    async fn preencher_cep_vazio(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        cep: String,
    ) -> Result<Option<i32>, DbError>;

    /// V3 — preenche os campos de endereço vazios a partir das mensagens de
    /// origem (a rajada que a IA leu, na ordem).
    async fn preencher_enderecos_vazios(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        mensagens_ids: Vec<i32>,
        candidatos: Vec<(&'static str, String)>,
    ) -> Result<Vec<&'static str>, DbError>;

    /// V3 — preenche o e-mail do contato do atendimento, se estiver vazio.
    async fn preencher_email_vazio(
        &self,
        ctx: &RequestContext,
        atendimento_id: i32,
        email: String,
    ) -> Result<Option<i32>, DbError>;

    /// B10 — tira (ou devolve) o cliente da lista.
    async fn definir_cliente_ativo(
        &self,
        ctx: &RequestContext,
        id: i32,
        ativo: bool,
    ) -> Result<bool, DbError>;

    /// B10 — os contatos ligados a um cliente.
    async fn contatos_do_cliente(
        &self,
        ctx: &RequestContext,
        cliente_id: i32,
    ) -> Result<Vec<infrastructure_postgres::clientes::clientes::ContatoVinculado>, DbError>;

    /// B10 — liga (ou desliga) um contato de um cliente. `false` = um dos dois
    /// não é deste tenant.
    async fn vincular_contato_cliente(
        &self,
        ctx: &RequestContext,
        cliente_id: i32,
        contato_id: i32,
        vincular: bool,
    ) -> Result<bool, DbError>;

    /// F2 (plano 47) — as empresas vivas do contato, a principal primeiro.
    async fn empresas_do_contato(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
    ) -> Result<Vec<infrastructure_postgres::clientes::clientes::EmpresaDoContato>, DbError>;

    /// F2 — troca a empresa principal e devolve a lista como ficou. `None` = o
    /// contato, a empresa ou o vínculo não existe neste tenant.
    async fn definir_empresa_principal(
        &self,
        ctx: &RequestContext,
        contato_id: i32,
        cliente_id: i32,
    ) -> Result<Option<Vec<infrastructure_postgres::clientes::clientes::EmpresaDoContato>>, DbError>;

    /// Tira (ou devolve) o contato da lista sem apagar o histórico.
    async fn definir_contato_ativo(
        &self,
        ctx: &RequestContext,
        id: i32,
        ativo: bool,
    ) -> Result<bool, DbError>;

    /// F2 — liga ou desliga a IA do contato. `false` = não achou no tenant.
    async fn definir_ia_do_contato(
        &self,
        ctx: &RequestContext,
        id: i32,
        habilitado: bool,
    ) -> Result<bool, DbError>;

    /// A1 (plano 44) — põe o contato na lista branca ou o tira dela (ver
    /// `whitelist::definir_para_contato`). `None` = não achou no tenant.
    async fn definir_lista_branca_do_contato(
        &self,
        ctx: &RequestContext,
        id: i32,
        na_lista: bool,
        simulacao: bool,
    ) -> Result<Option<infrastructure_postgres::integracoes::whitelist::EstadoListaBranca>, DbError>;

    /// D1 (plano 44) — simula ou aplica um lote de importação de contatos
    /// (ver `importacao::aplicar_itens`). Itens owned pelo `automock`.
    async fn importar_contatos(
        &self,
        ctx: &RequestContext,
        fonte: infrastructure_postgres::clientes::importacao::FonteDoLote,
        itens: Vec<domain_contatos::ItemDeAgenda>,
        pedido: infrastructure_postgres::clientes::importacao::PedidoDeImportacao,
    ) -> Result<infrastructure_postgres::clientes::importacao::DesfechoImportacao, DbError>;

    /// D1 — os lotes de importação do tenant.
    async fn listar_importacoes_de_contatos(
        &self,
        ctx: &RequestContext,
        limite: i64,
    ) -> Result<Vec<infrastructure_postgres::clientes::importacao::ImportacaoResumo>, DbError>;

    /// D1 — desfaz um lote (só os contatos criados e removíveis).
    async fn desfazer_importacao_de_contatos(
        &self,
        ctx: &RequestContext,
        importacao_id: i32,
    ) -> Result<infrastructure_postgres::clientes::importacao::DesfechoDesfazer, DbError>;

    /// B2 (plano 44) — o estado da pergunta e da sincronização da agenda das
    /// conexões do tenant (`id` filtra uma).
    async fn estado_da_agenda_das_conexoes(
        &self,
        ctx: &RequestContext,
        id: Option<i32>,
    ) -> Result<Vec<infrastructure_postgres::integracoes::agenda::EstadoDaAgenda>, DbError>;

    /// B2 — grava a resposta da pergunta do pareamento (a primeira vale).
    async fn responder_pergunta_da_agenda(
        &self,
        ctx: &RequestContext,
        instance_id: i32,
        sincronizar: bool,
    ) -> Result<Option<bool>, DbError>;

    /// F6 — liga ou desliga a IA de todos os contatos da busca, numa
    /// transação (ver `contatos::ia_em_lote`). `busca` owned pelo `automock`.
    async fn definir_ia_em_lote(
        &self,
        ctx: &RequestContext,
        busca: Option<String>,
        habilitado: bool,
        simulacao: bool,
        esperado: Option<i64>,
    ) -> Result<DesfechoIaLote, DbError>;
}
