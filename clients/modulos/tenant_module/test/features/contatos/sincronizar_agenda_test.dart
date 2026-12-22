import 'package:api_client/api_client.dart' as proto;
import 'package:api_client/testing.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:login_module/login_module.dart';
import 'package:mocktail/mocktail.dart';
import 'package:tenant_module/src/features/conexoes/data/datasources/conexoes_datasources.dart';
import 'package:tenant_module/src/features/conexoes/data/repositories/conexoes_repositories.dart';
import 'package:tenant_module/src/features/conexoes/domain/usecases/conexoes_usecases.dart';
import 'package:tenant_module/src/features/conexoes/presentation/controllers/conexoes_controllers.dart';
import 'package:tenant_module/src/features/conexoes/presentation/widgets/pareamento_dialog.dart';
import 'package:tenant_module/src/features/contatos/data/datasources/contatos_datasources.dart';
import 'package:tenant_module/src/features/contatos/data/repositories/contatos_repositories.dart';
import 'package:tenant_module/src/features/contatos/domain/model/agenda.dart';
import 'package:tenant_module/src/features/contatos/domain/services/agenda_do_celular.dart';
import 'package:tenant_module/src/features/contatos/domain/usecases/contatos_usecases.dart';
import 'package:tenant_module/src/features/contatos/presentation/controllers/contatos_controllers.dart';
import 'package:tenant_module/src/features/contatos/presentation/pages/contatos_page.dart';
import 'package:tenant_module/src/features/contatos/presentation/widgets/dialogo_sincronizar_agenda.dart';

class _MockAdminClient extends Mock implements proto.AdminServiceClient {}

class _MockAuthService extends Mock implements AuthService {}

/// B3 (plano 44) — sincronização da agenda do celular no app.
void main() {
  late _MockAdminClient client;
  final getIt = GetIt.instance;

  setUpAll(() {
    registerFallbackValue(proto.ListMyContatosRequest());
    registerFallbackValue(proto.ListMyWhatsappInstancesRequest());
    registerFallbackValue(proto.GetMyWhatsappInstanceStatusRequest());
    registerFallbackValue(proto.SincronizarContatosDaAgendaRequest());
    registerFallbackValue(proto.MyWhatsappInstanceIdRequest());
    registerFallbackValue(proto.ResponderPerguntaDaAgendaRequest());
  });
  setUp(() {
    client = _MockAdminClient();
    when(
      () => client.listMyContatos(any()),
    ).thenAnswer((_) => respostaGrpc(proto.ListMyContatosResponse()));
    when(() => client.responderPerguntaDaAgenda(any())).thenAnswer(
      (_) => respostaGrpc(proto.ResponderPerguntaDaAgendaResponse()),
    );
  });
  tearDown(() => getIt.reset());

  AgendaDoCelular agenda() => AgendaDoCelular(
    listar: ListarConexoesComAgendaUsecase(
      repository: ListarConexoesComAgendaRepository(
        datasource: ListarConexoesComAgendaDatasource(client: client),
      ),
    ),
    sincronizar: SincronizarAgendaUsecase(
      repository: SincronizarAgendaRepository(
        datasource: SincronizarAgendaDatasource(client: client),
      ),
    ),
    contar: ContarAgendaUsecase(
      repository: ContarAgendaRepository(
        datasource: ContarAgendaDatasource(client: client),
      ),
    ),
    responder: ResponderPerguntaAgendaUsecase(
      repository: ResponderPerguntaAgendaRepository(
        datasource: ResponderPerguntaAgendaDatasource(client: client),
      ),
    ),
  );

  proto.SincronizarContatosDaAgendaResponse previa({
    bool simulacao = true,
    bool aplicado = false,
    int novos = 3,
  }) => proto.SincronizarContatosDaAgendaResponse(
    simulacao: simulacao,
    aplicado: aplicado,
    contagens: proto.ContagensDeImportacao(
      novos: novos,
      nomesAAtualizar: 1,
      semTelefone: 2,
      aAplicar: novos + 1,
    ),
  );

  /// A prévia responde à simulação; [confirmacao], ao pedido de gravar.
  void servidorSincroniza([
    proto.SincronizarContatosDaAgendaResponse? confirmacao,
  ]) {
    when(() => client.sincronizarContatosDaAgenda(any())).thenAnswer((inv) {
      final req =
          inv.positionalArguments.first
              as proto.SincronizarContatosDaAgendaRequest;
      return respostaGrpc(
        req.simulacao
            ? previa()
            : confirmacao ?? previa(simulacao: false, aplicado: true),
      );
    });
  }

  List<proto.SincronizarContatosDaAgendaRequest> pedidos() => verify(
    () => client.sincronizarContatosDaAgenda(captureAny()),
  ).captured.cast<proto.SincronizarContatosDaAgendaRequest>();

  void servidorConta(List<int> contagens) {
    var i = 0;
    when(() => client.contarAgendaDaConexao(any())).thenAnswer((_) {
      final n = contagens[i < contagens.length ? i : contagens.length - 1];
      i++;
      return respostaGrpc(
        proto.ContarAgendaDaConexaoResponse(comNomeDaAgenda: n, total: n),
      );
    });
  }

  void telaGrande(WidgetTester tester) {
    tester.view.physicalSize = const Size(1400, 1600);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
  }

  const conexao = ConexaoComAgenda(
    id: 7,
    nome: 'Comercial',
    conectada: true,
    disponivel: true,
  );

  group('diálogo', () {
    Future<void> montar(WidgetTester tester, Widget dialogo) async {
      telaGrande(tester);
      await tester.pumpWidget(MaterialApp(home: Scaffold(body: dialogo)));
      await tester.pump();
      await tester.pump();
    }

    testWidgets('mostra a prévia e confirma com o número exato', (
      tester,
    ) async {
      servidorSincroniza();
      await montar(
        tester,
        DialogoSincronizarAgenda(
          agenda: agenda(),
          conexoes: const [conexao],
          gatilho: 'botao',
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Novos: 3'), findsOneWidget);
      expect(find.byKey(const ValueKey('agenda-sem-telefone')), findsOneWidget);
      expect(find.text(textoDoLimiteDaAgenda), findsOneWidget);

      await tester.tap(find.text('Sincronizar 4 contatos'));
      await tester.pumpAndSettle();

      final p = pedidos();
      expect(p, hasLength(2));
      expect(p.first.simulacao, isTrue);
      expect(p.first.instanceId, 7);
      expect(p.first.gatilho, 'botao');
      expect(p.first.iaAtiva, isFalse);
      expect(p.last.simulacao, isFalse);
      expect(p.last.esperado, 4);
    });

    testWidgets('contagem que mudou não grava e refaz a prévia', (
      tester,
    ) async {
      servidorSincroniza(previa(simulacao: false, novos: 5));
      await montar(
        tester,
        DialogoSincronizarAgenda(
          agenda: agenda(),
          conexoes: const [conexao],
          gatilho: 'botao',
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('confirmar-agenda')));
      await tester.pumpAndSettle();

      expect(
        find.byKey(const ValueKey('agenda-contagem-mudou')),
        findsOneWidget,
      );
      expect(find.text('Sincronizar 6 contatos'), findsOneWidget);
    });

    testWidgets('mudar uma opção refaz a prévia', (tester) async {
      servidorSincroniza();
      await montar(
        tester,
        DialogoSincronizarAgenda(
          agenda: agenda(),
          conexoes: const [conexao],
          gatilho: 'botao',
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('agenda-opcao-nao-renomear')));
      await tester.pumpAndSettle();

      final p = pedidos();
      expect(p, hasLength(2));
      expect(p.last.simulacao, isTrue);
      expect(p.last.naoRenomearDeClientes, isTrue);
    });

    testWidgets('com duas conexões, pergunta qual antes de ler', (
      tester,
    ) async {
      servidorSincroniza();
      await montar(
        tester,
        DialogoSincronizarAgenda(
          agenda: agenda(),
          conexoes: const [
            conexao,
            ConexaoComAgenda(
              id: 8,
              nome: 'Suporte',
              conectada: true,
              disponivel: true,
            ),
          ],
          gatilho: 'botao',
        ),
      );
      await tester.pumpAndSettle();
      verifyNever(() => client.sincronizarContatosDaAgenda(any()));

      await tester.tap(find.text('Suporte'));
      await tester.pumpAndSettle();

      expect(pedidos().single.instanceId, 8);
    });

    testWidgets('espera duas contagens iguais antes da prévia', (tester) async {
      servidorSincroniza();
      servidorConta([0, 40, 90, 90]);
      await montar(
        tester,
        DialogoSincronizarAgenda(
          agenda: agenda(),
          conexoes: const [conexao],
          gatilho: 'pareamento',
          aguardarAgenda: true,
        ),
      );
      expect(find.byKey(const ValueKey('aguardando-agenda')), findsOneWidget);

      // 0 → 40 → 90: a agenda ainda está chegando.
      await tester.pump(const Duration(seconds: 5));
      await tester.pump(const Duration(seconds: 5));
      await tester.pump();
      expect(find.byKey(const ValueKey('aguardando-agenda')), findsOneWidget);
      verifyNever(() => client.sincronizarContatosDaAgenda(any()));

      await tester.pump(const Duration(seconds: 5));
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('previa-agenda')), findsOneWidget);
      expect(pedidos().single.gatilho, 'pareamento');
    });

    testWidgets('no teto sem agenda, explica o que fazer', (tester) async {
      servidorConta([0]);
      await montar(
        tester,
        DialogoSincronizarAgenda(
          agenda: agenda(),
          conexoes: const [conexao],
          gatilho: 'pareamento',
          aguardarAgenda: true,
          limite: Duration.zero,
        ),
      );
      await tester.pumpAndSettle();

      expect(find.byKey(const ValueKey('agenda-nao-chegou')), findsOneWidget);
      expect(find.byKey(const ValueKey('confirmar-agenda')), findsNothing);
      verifyNever(() => client.sincronizarContatosDaAgenda(any()));
    });

    testWidgets('erro do servidor aparece sem detalhe técnico', (tester) async {
      when(
        () => client.sincronizarContatosDaAgenda(any()),
      ).thenAnswer((_) => falhaGrpc(proto.GrpcError.unavailable('fora do ar')));
      await montar(
        tester,
        DialogoSincronizarAgenda(
          agenda: agenda(),
          conexoes: const [conexao],
          gatilho: 'botao',
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('erro-agenda')), findsOneWidget);
      expect(find.textContaining('fora do ar'), findsNothing);
    });
  });

  void sessao(List<String> escopos) {
    final auth = _MockAuthService();
    when(() => auth.currentSession).thenReturn(
      Session(
        accessToken: 'a',
        refreshToken: 'r',
        expiresAt: DateTime(2030),
        tenantId: 't-1',
        scopes: escopos,
        isSuperuser: false,
      ),
    );
    getIt.registerSingleton<AuthService>(auth);
    getIt.registerSingleton<AgendaDoCelular>(agenda());
  }

  Future<void> montarPagina(WidgetTester tester, Widget pagina) async {
    telaGrande(tester);
    final router = GoRouter(
      initialLocation: '/',
      routes: [GoRoute(path: '/', builder: (_, _) => pagina)],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(MaterialApp.router(routerConfig: router));
    await tester.pumpAndSettle();
  }

  group('tela de contatos', () {
    void registrar(List<String> escopos) {
      getIt.registerSingleton<ContatosController>(
        ContatosController(
          listar: ListarContatosUsecase(
            repository: ListarContatosRepository(
              datasource: ListarContatosDatasource(client: client),
            ),
          ),
          criar: CriarContatoUsecase(
            repository: CriarContatoRepository(
              datasource: CriarContatoDatasource(client: client),
            ),
          ),
          atualizar: AtualizarContatoUsecase(
            repository: AtualizarContatoRepository(
              datasource: AtualizarContatoDatasource(client: client),
            ),
          ),
          definirAtivo: DefinirContatoAtivoUsecase(
            repository: DefinirContatoAtivoRepository(
              datasource: DefinirContatoAtivoDatasource(client: client),
            ),
          ),
          definirIa: DefinirIaDoContatoUsecase(
            repository: DefinirIaDoContatoRepository(
              datasource: DefinirIaDoContatoDatasource(client: client),
            ),
          ),
          iaEmLote: DefinirIaEmLoteUsecase(
            repository: DefinirIaEmLoteRepository(
              datasource: DefinirIaEmLoteDatasource(client: client),
            ),
          ),
          definirListaBranca: DefinirListaBrancaUsecase(
            repository: DefinirListaBrancaRepository(
              datasource: DefinirListaBrancaDatasource(client: client),
            ),
          ),
          importarArquivo: ImportarArquivoUsecase(
            repository: ImportarArquivoRepository(
              datasource: ImportarArquivoDatasource(client: client),
            ),
          ),
          listarImportacoes: ListarImportacoesUsecase(
            repository: ListarImportacoesRepository(
              datasource: ListarImportacoesDatasource(client: client),
            ),
          ),
          desfazerImportacao: DesfazerImportacaoUsecase(
            repository: DesfazerImportacaoRepository(
              datasource: DesfazerImportacaoDatasource(client: client),
            ),
          ),
        ),
      );
      sessao(escopos);
    }

    void conexaoDoServidor({
      bool disponivel = true,
      bool pergunta = false,
      bool pendente = false,
    }) {
      when(() => client.listMyWhatsappInstances(any())).thenAnswer(
        (_) => respostaGrpc(
          proto.ListMyWhatsappInstancesResponse(
            instancias: [
              proto.MyWhatsappInstance(
                id: 7,
                name: 'Comercial',
                connectionState: 'connected',
                agendaDisponivel: disponivel,
                agendaPerguntaPendente: pergunta,
                agendaSincronizacaoPendente: pendente,
              ),
            ],
          ),
        ),
      );
    }

    testWidgets('sem permissão, nem botão nem faixa', (tester) async {
      conexaoDoServidor(pergunta: true);
      registrar(const ['clientes:read', 'clientes:write']);
      await montarPagina(tester, const ContatosPage());

      expect(find.byKey(const ValueKey('sincronizar-contatos')), findsNothing);
      expect(find.byKey(const ValueKey('faixa-agenda-7')), findsNothing);
      verifyNever(() => client.listMyWhatsappInstances(any()));
    });

    testWidgets('canal sem agenda não oferece o botão', (tester) async {
      conexaoDoServidor(disponivel: false);
      registrar(const ['operacional:admin', 'clientes:read']);
      await montarPagina(tester, const ContatosPage());

      expect(find.byKey(const ValueKey('sincronizar-contatos')), findsNothing);
    });

    testWidgets('o botão abre a prévia da conexão', (tester) async {
      conexaoDoServidor();
      servidorSincroniza();
      registrar(const ['operacional:admin', 'clientes:read']);
      await montarPagina(tester, const ContatosPage());
      expect(find.byKey(const ValueKey('faixa-agenda-7')), findsNothing);

      await tester.tap(find.byKey(const ValueKey('sincronizar-contatos')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('confirmar-agenda')));
      await tester.pumpAndSettle();

      expect(find.textContaining('Sincronização concluída'), findsOneWidget);
      // A lista recarrega para mostrar quem entrou.
      verify(() => client.listMyContatos(any())).called(2);
    });

    testWidgets('a faixa faz a pergunta; "Agora não" só grava a resposta', (
      tester,
    ) async {
      conexaoDoServidor(pergunta: true);
      registrar(const ['operacional:admin', 'clientes:read']);
      await montarPagina(tester, const ContatosPage());

      await tester.tap(find.byKey(const ValueKey('revisar-agenda-7')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('agenda-agora-nao')));
      await tester.pumpAndSettle();

      final resposta =
          verify(
                () => client.responderPerguntaDaAgenda(captureAny()),
              ).captured.single
              as proto.ResponderPerguntaDaAgendaRequest;
      expect(resposta.instanceId, 7);
      expect(resposta.sincronizar, isFalse);
      verifyNever(() => client.sincronizarContatosDaAgenda(any()));
    });

    testWidgets('resposta que não gravou não abre a sincronização', (
      tester,
    ) async {
      conexaoDoServidor(pergunta: true);
      when(
        () => client.responderPerguntaDaAgenda(any()),
      ).thenAnswer((_) => falhaGrpc(proto.GrpcError.unavailable()));
      registrar(const ['operacional:admin', 'clientes:read']);
      await montarPagina(tester, const ContatosPage());

      await tester.tap(find.byKey(const ValueKey('revisar-agenda-7')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('agenda-sim')));
      await tester.pumpAndSettle();

      expect(find.byType(SnackBar), findsOneWidget);
      expect(find.byType(DialogoSincronizarAgenda), findsNothing);
    });

    testWidgets('pendência já respondida vai direto à sincronização', (
      tester,
    ) async {
      conexaoDoServidor(pendente: true);
      servidorConta([12]);
      servidorSincroniza();
      registrar(const ['operacional:admin', 'clientes:read']);
      await montarPagina(tester, const ContatosPage());

      await tester.tap(find.byKey(const ValueKey('revisar-agenda-7')));
      await tester.pump();
      await tester.pump(const Duration(seconds: 5));
      await tester.pumpAndSettle();

      expect(find.byKey(const ValueKey('previa-agenda')), findsOneWidget);
      verifyNever(() => client.responderPerguntaDaAgenda(any()));
    });
  });

  group('pareamento', () {
    Future<void> abrir(
      WidgetTester tester, {
      required bool pergunta,
      List<String> escopos = const ['operacional:admin'],
    }) async {
      when(() => client.listMyWhatsappInstances(any())).thenAnswer(
        (_) => respostaGrpc(proto.ListMyWhatsappInstancesResponse()),
      );
      when(() => client.getMyWhatsappInstanceStatus(any())).thenAnswer(
        (_) => respostaGrpc(
          proto.GetMyWhatsappInstanceStatusResponse(
            connectionState: 'connected',
            agendaPerguntaPendente: pergunta,
          ),
        ),
      );
      sessao(escopos);
      final controller = ConexoesController(
        listar: ListarConexoesUsecase(
          repository: ListarConexoesRepository(
            datasource: ListarConexoesDatasource(client: client),
          ),
        ),
        reconectar: ReconectarConexaoUsecase(
          repository: ReconectarConexaoRepository(
            datasource: ReconectarConexaoDatasource(client: client),
          ),
        ),
        remover: RemoverConexaoUsecase(
          repository: RemoverConexaoRepository(
            datasource: RemoverConexaoDatasource(client: client),
          ),
        ),
        criar: CriarConexaoUsecase(
          repository: CriarConexaoRepository(
            datasource: CriarConexaoDatasource(client: client),
          ),
        ),
        pareamento: EstadoPareamentoUsecase(
          repository: EstadoPareamentoRepository(
            datasource: EstadoPareamentoDatasource(client: client),
          ),
        ),
        respostaBot: DefinirRespostaBotUsecase(
          repository: DefinirRespostaBotRepository(
            datasource: DefinirRespostaBotDatasource(client: client),
          ),
        ),
      );
      await montarPagina(
        tester,
        Scaffold(
          body: Builder(
            builder: (context) => TextButton(
              onPressed: () => mostrarPareamento(
                context,
                controller: controller,
                id: 7,
                nome: 'Comercial',
              ),
              child: const Text('parear'),
            ),
          ),
        ),
      );
      await tester.tap(find.text('parear'));
      await tester.pumpAndSettle();
    }

    final pergunta = find.byKey(const ValueKey('pergunta-agenda-pareamento'));

    testWidgets('sem pergunta pendente, só anuncia a conexão', (tester) async {
      await abrir(tester, pergunta: false);
      expect(pergunta, findsNothing);
      expect(find.textContaining('WhatsApp conectado'), findsOneWidget);
    });

    testWidgets('quem não administra não é perguntado', (tester) async {
      await abrir(tester, pergunta: true, escopos: const ['clientes:read']);
      expect(pergunta, findsNothing);
    });

    testWidgets('"Agora não" grava e volta ao aviso de conectado', (
      tester,
    ) async {
      await abrir(tester, pergunta: true);
      expect(pergunta, findsOneWidget);

      await tester.tap(
        find.byKey(const ValueKey('pareamento-agenda-agora-nao')),
      );
      await tester.pumpAndSettle();

      expect(pergunta, findsNothing);
      expect(find.text('Fechar'), findsOneWidget);
      final resposta =
          verify(
                () => client.responderPerguntaDaAgenda(captureAny()),
              ).captured.single
              as proto.ResponderPerguntaDaAgendaRequest;
      expect(resposta.sincronizar, isFalse);
    });

    testWidgets('"Sim" espera a agenda e mostra a prévia', (tester) async {
      servidorConta([12]);
      servidorSincroniza();
      await abrir(tester, pergunta: true);

      await tester.tap(find.byKey(const ValueKey('pareamento-agenda-sim')));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 400));
      expect(find.byKey(const ValueKey('aguardando-agenda')), findsOneWidget);

      await tester.pump(const Duration(seconds: 5));
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('previa-agenda')), findsOneWidget);
      expect(pedidos().single.gatilho, 'pareamento');
    });

    testWidgets('falha ao gravar mantém a pergunta com o motivo', (
      tester,
    ) async {
      when(
        () => client.responderPerguntaDaAgenda(any()),
      ).thenAnswer((_) => falhaGrpc(proto.GrpcError.unavailable()));
      await abrir(tester, pergunta: true);

      await tester.tap(find.byKey(const ValueKey('pareamento-agenda-sim')));
      await tester.pumpAndSettle();

      expect(pergunta, findsOneWidget);
      expect(
        find.byKey(const ValueKey('erro-resposta-agenda')),
        findsOneWidget,
      );
    });
  });
}
