import 'features/clientes/data/datasources/clientes_datasources.dart';
import 'features/clientes/data/repositories/clientes_repositories.dart';
import 'features/clientes/domain/usecases/clientes_usecases.dart';
import 'features/clientes/presentation/routes/clientes_routes.dart';

import 'package:dependencies_module/dependencies_module.dart';

import 'features/campos/presentation/routes/campos_routes.dart';
import 'features/campos/domain/usecases/campos_usecases.dart';
import 'features/campos/data/repositories/campos_repositories.dart';
import 'features/campos/data/datasources/campos_datasources.dart';
import 'features/conexoes/data/datasources/conexoes_datasources.dart';
import 'features/conexoes/data/repositories/conexoes_repositories.dart';
import 'features/conexoes/domain/usecases/conexoes_usecases.dart';
import 'features/conexoes/presentation/routes/conexoes_routes.dart';
import 'features/contatos/data/datasources/contatos_datasources.dart';
import 'features/contatos/data/repositories/contatos_repositories.dart';
import 'features/contatos/domain/usecases/contatos_usecases.dart';
import 'features/contatos/domain/services/agenda_do_celular.dart';
import 'features/contatos/domain/services/juncao_de_contatos.dart';
import 'features/contatos/domain/services/cadastro_de_contato.dart';
import 'features/contatos/presentation/routes/contatos_routes.dart';
import 'features/versao/data/versao_datasource.dart';
import 'features/versao/domain/versao_do_app.dart';
import 'features/ignorados/data/datasources/ignorados_datasources.dart';
import 'features/ignorados/data/repositories/ignorados_repositories.dart';
import 'features/ignorados/domain/usecases/ignorados_usecases.dart';
import 'features/ignorados/presentation/routes/ignorados_routes.dart';
import 'features/fluxos/data/datasources/fluxos_datasources.dart';
import 'features/fluxos/data/repositories/fluxos_repositories.dart';
import 'features/fluxos/domain/usecases/fluxos_usecases.dart';
import 'features/fluxos/presentation/routes/fluxos_routes.dart';
import 'features/painel/data/datasources/painel_datasources.dart';
import 'features/painel/data/repositories/painel_repositories.dart';
import 'features/painel/domain/usecases/painel_usecases.dart';
import 'features/painel/presentation/routes/painel_routes.dart';
import 'features/equipe/data/datasources/equipe_datasources.dart';
import 'features/equipe/data/repositories/equipe_repositories.dart';
import 'features/equipe/domain/usecases/equipe_usecases.dart';
import 'features/equipe/presentation/routes/equipe_routes.dart';
import 'features/config/data/datasources/config_datasources.dart';
import 'features/config/data/repositories/config_repositories.dart';
import 'features/config/domain/usecases/config_usecases.dart';
import 'features/config/presentation/routes/tenant_own_config_route.dart';
import 'features/convites/data/datasources/convites_datasources.dart';
import 'features/convites/data/repositories/convites_repositories.dart';
import 'features/convites/domain/usecases/convites_usecases.dart';
import 'features/convites/presentation/routes/accept_invite_route.dart';
import 'features/convites/presentation/routes/invites_route.dart';
import 'features/integracoes/data/datasources/integracoes_datasources.dart';
import 'features/integracoes/data/repositories/integracoes_repositories.dart';
import 'features/integracoes/domain/usecases/integracoes_usecases.dart';
import 'features/integracoes/presentation/routes/integracoes_route.dart';
import 'features/pagamento/data/datasources/pagamento_datasources.dart';
import 'features/pagamento/data/repositories/pagamento_repositories.dart';
import 'features/pagamento/domain/usecases/pagamento_usecases.dart';
import 'features/pagamento/presentation/routes/pagamento_route.dart';
import 'features/usuarios/data/datasources/usuarios_datasources.dart';
import 'features/usuarios/data/repositories/usuarios_repositories.dart';
import 'features/usuarios/domain/usecases/usuarios_usecases.dart';
import 'features/usuarios/presentation/routes/tenant_users_route.dart';
import 'features/transferencia/data/datasources/transferencia_datasources.dart';
import 'features/transferencia/data/repositories/transferencia_repositories.dart';
import 'features/transferencia/domain/usecases/transferencia_usecases.dart';
import 'features/transferencia/presentation/routes/transferencia_routes.dart';

/// Módulo do painel do tenant (N3), em três features: **convites**,
/// **usuarios** (papéis e `flow_permissions`) e **config** (persona do bot,
/// modelos de IA, chaves de API).
///
/// Reusa o `AdminServiceClient` gRPC-Web já exposto pelo `GrpcApiClient` global —
/// os RPCs daqui são tenant-scoped (guard `exigir_autenticado_do_metadata`, não
/// superuser), e nenhum deles recebe `tenant_id`: o servidor o resolve a partir
/// da sessão.
///
/// A cadeia de cada operação (`Datasource → Repository → Usecase`) é montada
/// aqui. O `TenantAdminService` de 8 métodos e o `TenantAdminServiceImpl` que
/// repetia o mesmo `try/catch` oito vezes deixaram de existir.
final class TenantModule extends AppModule {
  @override
  void globalBinds(Injector i) {
    // ── painel ────────────────────────────────────────────────────────────
    i.lazySingleton<CarregarPainelUsecase>(
      () => CarregarPainelUsecase(
        repository: CarregarPainelRepository(
          datasource: CarregarPainelDatasource(client: _adminClient()),
        ),
      ),
    );

    // ── equipe (departamentos e atendentes) ───────────────────────────────
    i.lazySingleton<CarregarEquipeUsecase>(
      () => CarregarEquipeUsecase(
        repository: CarregarEquipeRepository(
          datasource: CarregarEquipeDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<CriarDepartamentoUsecase>(
      () => CriarDepartamentoUsecase(
        repository: CriarDepartamentoRepository(
          datasource: CriarDepartamentoDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<AtualizarDepartamentoUsecase>(
      () => AtualizarDepartamentoUsecase(
        repository: AtualizarDepartamentoRepository(
          datasource: AtualizarDepartamentoDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<DesativarDepartamentoUsecase>(
      () => DesativarDepartamentoUsecase(
        repository: DesativarDepartamentoRepository(
          datasource: DesativarDepartamentoDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<CriarAtendenteUsecase>(
      () => CriarAtendenteUsecase(
        repository: CriarAtendenteRepository(
          datasource: CriarAtendenteDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<AtualizarAtendenteUsecase>(
      () => AtualizarAtendenteUsecase(
        repository: AtualizarAtendenteRepository(
          datasource: AtualizarAtendenteDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<DesativarAtendenteUsecase>(
      () => DesativarAtendenteUsecase(
        repository: DesativarAtendenteRepository(
          datasource: DesativarAtendenteDatasource(client: _adminClient()),
        ),
      ),
    );

    // ── campos do cartão de atendimento (N9 E13) ──────────────────────────
    i.lazySingleton<ListarCamposUsecase>(
      () => ListarCamposUsecase(
        repository: ListarCamposRepository(
          datasource: ListarCamposDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<CriarCampoUsecase>(
      () => CriarCampoUsecase(
        repository: CriarCampoRepository(
          datasource: CriarCampoDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<AtualizarCampoUsecase>(
      () => AtualizarCampoUsecase(
        repository: AtualizarCampoRepository(
          datasource: AtualizarCampoDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<DesativarCampoUsecase>(
      () => DesativarCampoUsecase(
        repository: DesativarCampoRepository(
          datasource: DesativarCampoDatasource(client: _adminClient()),
        ),
      ),
    );
    // ── fluxos de atendimento e etapas ────────────────────────────────────
    i.lazySingleton<ListarFluxosUsecase>(
      () => ListarFluxosUsecase(
        repository: ListarFluxosRepository(
          datasource: ListarFluxosDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<CriarFluxoUsecase>(
      () => CriarFluxoUsecase(
        repository: CriarFluxoRepository(
          datasource: CriarFluxoDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<AtualizarFluxoUsecase>(
      () => AtualizarFluxoUsecase(
        repository: AtualizarFluxoRepository(
          datasource: AtualizarFluxoDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<DesativarFluxoUsecase>(
      () => DesativarFluxoUsecase(
        repository: DesativarFluxoRepository(
          datasource: DesativarFluxoDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<ListarEtapasUsecase>(
      () => ListarEtapasUsecase(
        repository: ListarEtapasRepository(
          datasource: ListarEtapasDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<CriarEtapaUsecase>(
      () => CriarEtapaUsecase(
        repository: CriarEtapaRepository(
          datasource: CriarEtapaDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<AtualizarEtapaUsecase>(
      () => AtualizarEtapaUsecase(
        repository: AtualizarEtapaRepository(
          datasource: AtualizarEtapaDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<DesativarEtapaUsecase>(
      () => DesativarEtapaUsecase(
        repository: DesativarEtapaRepository(
          datasource: DesativarEtapaDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<MoverEtapaUsecase>(
      () => MoverEtapaUsecase(
        repository: MoverEtapaRepository(
          datasource: MoverEtapaDatasource(client: _adminClient()),
        ),
      ),
    );

    // ── conexões de WhatsApp ──────────────────────────────────────────────
    i.lazySingleton<ListarConexoesUsecase>(
      () => ListarConexoesUsecase(
        repository: ListarConexoesRepository(
          datasource: ListarConexoesDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<ReconectarConexaoUsecase>(
      () => ReconectarConexaoUsecase(
        repository: ReconectarConexaoRepository(
          datasource: ReconectarConexaoDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<RemoverConexaoUsecase>(
      () => RemoverConexaoUsecase(
        repository: RemoverConexaoRepository(
          datasource: RemoverConexaoDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<CriarConexaoUsecase>(
      () => CriarConexaoUsecase(
        repository: CriarConexaoRepository(
          datasource: CriarConexaoDatasource(client: _adminClient()),
        ),
      ),
    );
    // Contrato de canal: catálogo de provedores e conexão por credenciais.
    i.lazySingleton<ListarProvedoresUsecase>(
      () => ListarProvedoresUsecase(
        repository: ListarProvedoresRepository(
          datasource: ListarProvedoresDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<ConectarCanalUsecase>(
      () => ConectarCanalUsecase(
        repository: ConectarCanalRepository(
          datasource: ConectarCanalDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<DefinirRespostaBotUsecase>(
      () => DefinirRespostaBotUsecase(
        repository: DefinirRespostaBotRepository(
          datasource: DefinirRespostaBotDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<EstadoPareamentoUsecase>(
      () => EstadoPareamentoUsecase(
        repository: EstadoPareamentoRepository(
          datasource: EstadoPareamentoDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<DesconectarConexaoUsecase>(
      () => DesconectarConexaoUsecase(
        repository: DesconectarConexaoRepository(
          datasource: DesconectarConexaoDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<DefinirDepartamentoDaConexaoUsecase>(
      () => DefinirDepartamentoDaConexaoUsecase(
        repository: DefinirDepartamentoDaConexaoRepository(
          datasource: DefinirDepartamentoDaConexaoDatasource(
            client: _adminClient(),
          ),
        ),
      ),
    );
    i.lazySingleton<RenomearConexaoUsecase>(
      () => RenomearConexaoUsecase(
        repository: RenomearConexaoRepository(
          datasource: RenomearConexaoDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<DetalheDaConexaoUsecase>(
      () => DetalheDaConexaoUsecase(
        repository: DetalheDaConexaoRepository(
          datasource: DetalheDaConexaoDatasource(client: _adminClient()),
        ),
      ),
    );

    i.lazySingleton<ListarNaoEntreguesUsecase>(
      () => ListarNaoEntreguesUsecase(
        repository: ListarNaoEntreguesRepository(
          datasource: ListarNaoEntreguesDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<ReenviarNaoEntregueUsecase>(
      () => ReenviarNaoEntregueUsecase(
        repository: ReenviarNaoEntregueRepository(
          datasource: ReenviarNaoEntregueDatasource(client: _adminClient()),
        ),
      ),
    );

    // ── versão do app (P11) ────────────────────────────────────────────────
    i.lazySingleton<ConsultarVersaoUsecase>(
      () => ConsultarVersaoUsecase(
        repository: ConsultarVersaoRepository(
          datasource: ConsultarVersaoDatasource(client: _adminClient()),
        ),
      ),
    );

    // ── números ignorados (P7) ─────────────────────────────────────────────
    i.lazySingleton<ListarIgnoradosUsecase>(
      () => ListarIgnoradosUsecase(
        repository: ListarIgnoradosRepository(
          datasource: ListarIgnoradosDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<CriarIgnoradoUsecase>(
      () => CriarIgnoradoUsecase(
        repository: CriarIgnoradoRepository(
          datasource: CriarIgnoradoDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<AtualizarIgnoradoUsecase>(
      () => AtualizarIgnoradoUsecase(
        repository: AtualizarIgnoradoRepository(
          datasource: AtualizarIgnoradoDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<RemoverIgnoradoUsecase>(
      () => RemoverIgnoradoUsecase(
        repository: RemoverIgnoradoRepository(
          datasource: RemoverIgnoradoDatasource(client: _adminClient()),
        ),
      ),
    );

    // ── contatos ──────────────────────────────────────────────────────────
    // ── clientes (B10 / N11 E5) ────────────────────────────────────────────
    i.lazySingleton<ListarClientesUsecase>(
      () => ListarClientesUsecase(
        repository: ListarClientesRepository(
          datasource: ListarClientesDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<SalvarClienteUsecase>(
      () => SalvarClienteUsecase(
        repository: SalvarClienteRepository(
          datasource: SalvarClienteDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<DefinirClienteAtivoUsecase>(
      () => DefinirClienteAtivoUsecase(
        repository: DefinirClienteAtivoRepository(
          datasource: DefinirClienteAtivoDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<ListarContatosDoClienteUsecase>(
      () => ListarContatosDoClienteUsecase(
        repository: ListarContatosDoClienteRepository(
          datasource: ListarContatosDoClienteDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<VincularContatoUsecase>(
      () => VincularContatoUsecase(
        repository: VincularContatoRepository(
          datasource: VincularContatoDatasource(client: _adminClient()),
        ),
      ),
    );
    // C3 (plano 44) — "Buscar" o CNPJ no cadastro de cliente.
    i.lazySingleton<ConsultarCnpjUsecase>(
      () => ConsultarCnpjUsecase(
        repository: ConsultarCnpjRepository(
          datasource: ConsultarCnpjDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<ListarContatosUsecase>(
      () => ListarContatosUsecase(
        repository: ListarContatosRepository(
          datasource: ListarContatosDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<CriarContatoUsecase>(
      () => CriarContatoUsecase(
        repository: CriarContatoRepository(
          datasource: CriarContatoDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<AtualizarContatoUsecase>(
      () => AtualizarContatoUsecase(
        repository: AtualizarContatoRepository(
          datasource: AtualizarContatoDatasource(client: _adminClient()),
        ),
      ),
    );
    // F1 (plano 47) — os e-mails do contato e a janela do cadastro, que abre na
    // tela de Contatos e na ficha do atendimento.
    i.lazySingleton<SalvarEmailUsecase>(
      () => SalvarEmailUsecase(
        repository: SalvarEmailRepository(
          datasource: SalvarEmailDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<RemoverEmailUsecase>(
      () => RemoverEmailUsecase(
        repository: RemoverEmailRepository(
          datasource: RemoverEmailDatasource(client: _adminClient()),
        ),
      ),
    );
    // F2 (plano 47) — as empresas do contato.
    i.lazySingleton<AlterarNumeroUsecase>(
      () => AlterarNumeroUsecase(
        repository: AlterarNumeroRepository(
          datasource: AlterarNumeroDatasource(client: _adminClient()),
        ),
      ),
    );
    // F2 (plano 47) — as empresas do contato.
    i.lazySingleton<AlterarEmpresaUsecase>(
      () => AlterarEmpresaUsecase(
        repository: AlterarEmpresaRepository(
          datasource: AlterarEmpresaDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<CadastroDeContato>(
      () => CadastroDeContato(
        listar: inject<ListarContatosUsecase>(),
        criar: inject<CriarContatoUsecase>(),
        atualizar: inject<AtualizarContatoUsecase>(),
        salvarEmail: inject<SalvarEmailUsecase>(),
        removerEmail: inject<RemoverEmailUsecase>(),
        alterarNumero: inject<AlterarNumeroUsecase>(),
        alterarEmpresa: inject<AlterarEmpresaUsecase>(),
      ),
    );
    i.lazySingleton<DefinirContatoAtivoUsecase>(
      () => DefinirContatoAtivoUsecase(
        repository: DefinirContatoAtivoRepository(
          datasource: DefinirContatoAtivoDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<DefinirIaEmLoteUsecase>(
      () => DefinirIaEmLoteUsecase(
        repository: DefinirIaEmLoteRepository(
          datasource: DefinirIaEmLoteDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<DefinirIaDoContatoUsecase>(
      () => DefinirIaDoContatoUsecase(
        repository: DefinirIaDoContatoRepository(
          datasource: DefinirIaDoContatoDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<DefinirListaBrancaUsecase>(
      () => DefinirListaBrancaUsecase(
        repository: DefinirListaBrancaRepository(
          datasource: DefinirListaBrancaDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<ImportarArquivoUsecase>(
      () => ImportarArquivoUsecase(
        repository: ImportarArquivoRepository(
          datasource: ImportarArquivoDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<ListarImportacoesUsecase>(
      () => ListarImportacoesUsecase(
        repository: ListarImportacoesRepository(
          datasource: ListarImportacoesDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<DesfazerImportacaoUsecase>(
      () => DesfazerImportacaoUsecase(
        repository: DesfazerImportacaoRepository(
          datasource: DesfazerImportacaoDatasource(client: _adminClient()),
        ),
      ),
    );
    // F5 (plano 47) — juntar contatos da mesma pessoa.
    i.lazySingleton<JuncaoDeContatos>(
      () => JuncaoDeContatos(
        prever: PreverUniaoUsecase(
          repository: PreverUniaoRepository(
            datasource: PreverUniaoDatasource(client: _adminClient()),
          ),
        ),
        juntar: JuntarContatosUsecase(
          repository: JuntarContatosRepository(
            datasource: JuntarContatosDatasource(client: _adminClient()),
          ),
        ),
        listar: ListarUnioesUsecase(
          repository: ListarUnioesRepository(
            datasource: ListarUnioesDatasource(client: _adminClient()),
          ),
        ),
        desfazer: DesfazerUniaoUsecase(
          repository: DesfazerUniaoRepository(
            datasource: DesfazerUniaoDatasource(client: _adminClient()),
          ),
        ),
        sugerir: ListarSugestoesUsecase(
          repository: ListarSugestoesRepository(
            datasource: ListarSugestoesDatasource(client: _adminClient()),
          ),
        ),
        marcarDistintos: MarcarDistintosUsecase(
          repository: MarcarDistintosRepository(
            datasource: MarcarDistintosDatasource(client: _adminClient()),
          ),
        ),
      ),
    );
    // B3 (plano 44) — a agenda do celular (tela de contatos e pareamento).
    i.lazySingleton<AgendaDoCelular>(
      () => AgendaDoCelular(
        listar: ListarConexoesComAgendaUsecase(
          repository: ListarConexoesComAgendaRepository(
            datasource: ListarConexoesComAgendaDatasource(
              client: _adminClient(),
            ),
          ),
        ),
        sincronizar: SincronizarAgendaUsecase(
          repository: SincronizarAgendaRepository(
            datasource: SincronizarAgendaDatasource(client: _adminClient()),
          ),
        ),
        contar: ContarAgendaUsecase(
          repository: ContarAgendaRepository(
            datasource: ContarAgendaDatasource(client: _adminClient()),
          ),
        ),
        responder: ResponderPerguntaAgendaUsecase(
          repository: ResponderPerguntaAgendaRepository(
            datasource: ResponderPerguntaAgendaDatasource(
              client: _adminClient(),
            ),
          ),
        ),
      ),
    );

    // ── pagamento da assinatura (pós-login) ───────────────────────────────
    i.lazySingleton<QuitarAssinaturaUsecase>(
      () => QuitarAssinaturaUsecase(
        repository: QuitarAssinaturaRepository(
          datasource: QuitarAssinaturaDatasource(client: _adminClient()),
        ),
      ),
    );

    // ── convites ──────────────────────────────────────────────────────────
    i.lazySingleton<CreateInviteUsecase>(
      () => CreateInviteUsecase(
        repository: CreateInviteRepository(
          datasource: CreateInviteDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<ListInvitesUsecase>(
      () => ListInvitesUsecase(
        repository: ListInvitesRepository(
          datasource: ListInvitesDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<RevokeInviteUsecase>(
      () => RevokeInviteUsecase(
        repository: RevokeInviteRepository(
          datasource: RevokeInviteDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<AcceptInviteUsecase>(
      () => AcceptInviteUsecase(
        repository: AcceptInviteRepository(
          datasource: AcceptInviteDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<ReenviarConviteUsecase>(
      () => ReenviarConviteUsecase(
        repository: ReenviarConviteRepository(
          datasource: ReenviarConviteDatasource(client: _adminClient()),
        ),
      ),
    );

    // ── usuarios ──────────────────────────────────────────────────────────
    i.lazySingleton<ListTenantUsersUsecase>(
      () => ListTenantUsersUsecase(
        repository: ListTenantUsersRepository(
          datasource: ListTenantUsersDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<UpdateTenantUserUsecase>(
      () => UpdateTenantUserUsecase(
        repository: UpdateTenantUserRepository(
          datasource: UpdateTenantUserDatasource(client: _adminClient()),
        ),
      ),
    );

    // ── integracoes (aplicativos de IA conectados por OAuth — N13.8) ─────
    i.lazySingleton<ListMcpGrantsUsecase>(
      () => ListMcpGrantsUsecase(
        repository: ListMcpGrantsRepository(
          datasource: ListMcpGrantsDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<ListarAtividadeUsecase>(
      () => ListarAtividadeUsecase(
        repository: ListarAtividadeRepository(
          datasource: ListarAtividadeDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<AjustarEscoposMcpGrantUsecase>(
      () => AjustarEscoposMcpGrantUsecase(
        repository: AjustarEscoposMcpGrantRepository(
          datasource: AjustarEscoposMcpGrantDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<RevokeMcpGrantUsecase>(
      () => RevokeMcpGrantUsecase(
        repository: RevokeMcpGrantRepository(
          datasource: RevokeMcpGrantDatasource(client: _adminClient()),
        ),
      ),
    );

    // ── config ────────────────────────────────────────────────────────────
    i.lazySingleton<GetMyTenantConfigUsecase>(
      () => GetMyTenantConfigUsecase(
        repository: GetMyTenantConfigRepository(
          datasource: GetMyTenantConfigDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<UpdateConfigAvancadaUsecase>(
      () => UpdateConfigAvancadaUsecase(
        repository: UpdateConfigAvancadaRepository(
          datasource: UpdateConfigAvancadaDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<UpdateMyTenantConfigUsecase>(
      () => UpdateMyTenantConfigUsecase(
        repository: UpdateMyTenantConfigRepository(
          datasource: UpdateMyTenantConfigDatasource(client: _adminClient()),
        ),
      ),
    );

    // ── transferência para atendente (plano ia-engine-jev) ────────────────
    i.lazySingleton<CarregarTransferenciaUsecase>(
      () => CarregarTransferenciaUsecase(
        repository: CarregarTransferenciaRepository(
          datasource: CarregarTransferenciaDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<SalvarRegraUsecase>(
      () => SalvarRegraUsecase(
        repository: SalvarRegraRepository(
          datasource: SalvarRegraDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<DefinirRegraAtivaUsecase>(
      () => DefinirRegraAtivaUsecase(
        repository: DefinirRegraAtivaRepository(
          datasource: DefinirRegraAtivaDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<DefinirSinaisUsecase>(
      () => DefinirSinaisUsecase(
        repository: DefinirSinaisRepository(
          datasource: DefinirSinaisDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<TestarRegraUsecase>(
      () => TestarRegraUsecase(
        repository: TestarRegraRepository(
          datasource: TestarRegraDatasource(client: _adminClient()),
        ),
      ),
    );
    i.lazySingleton<GerarSugestoesUsecase>(
      () => GerarSugestoesUsecase(
        repository: GerarSugestoesRepository(
          datasource: GerarSugestoesDatasource(client: _adminClient()),
        ),
      ),
    );
  }

  @override
  List<GetItModule> routes() => [
    AcceptInviteRoute(),
    InvitesRoute(),
    TenantUsersRoute(),
    TenantOwnConfigRoute(),
    IntegracoesRoute(),
    ConexoesRoute(),
    IgnoradosRoute(),
    TransferenciaRoute(),
    ContatosRoute(),
    ClientesRoute(),
    EquipeRoute(),
    CamposRoute(),
    FluxosRoute(),
    EtapasFluxoRoute(),
    PainelRoute(),
    PagamentoRoute(),
  ];

  /// Stub gRPC do admin, extraído do `ApiClient` global da plataforma.
  static AdminServiceClient _adminClient() {
    final client = inject<ApiClient>();
    if (client is! GrpcTransport) {
      throw StateError('ApiClient não é do tipo GrpcTransport esperado.');
    }
    return client.admin;
  }
}
