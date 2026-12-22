import 'package:api_client/api_client.dart' as proto;
import 'package:api_client/testing.dart';
import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:login_module/login_module.dart';
import 'package:mocktail/mocktail.dart';
import 'package:operacional_module/operacional_module.dart'
    show AvatarDoContato;
import 'package:presentation_module/presentation_module.dart';
import 'package:return_success_or_error/return_success_or_error.dart';
import 'package:tenant_module/src/features/contatos/data/datasources/contatos_datasources.dart';
import 'package:tenant_module/src/features/contatos/data/repositories/contatos_repositories.dart';
import 'package:tenant_module/src/features/contatos/domain/errors/contatos_errors.dart';
import 'package:tenant_module/src/features/contatos/domain/model/contato.dart';
import 'package:tenant_module/src/features/contatos/domain/parameters/contatos_parameters.dart';
import 'package:tenant_module/src/features/contatos/domain/services/juncao_de_contatos.dart';
import 'package:tenant_module/src/features/contatos/domain/usecases/contatos_usecases.dart';
import 'package:tenant_module/src/features/contatos/presentation/controllers/contatos_controllers.dart';
import 'package:tenant_module/src/features/contatos/presentation/pages/contatos_page.dart';

import 'support/juncao.dart';

class _MockAdminClient extends Mock implements proto.AdminServiceClient {}

class _MockAuthService extends Mock implements AuthService {}

void main() {
  late _MockAdminClient client;
  final getIt = GetIt.instance;

  setUpAll(() {
    registerFallbackValue(proto.ListMyContatosRequest());
    registerFallbackValue(proto.PreverUniaoDeContatosRequest());
    registerFallbackValue(proto.ListarSugestoesDeUniaoRequest());
    registerFallbackValue(proto.DefinirIaDoContatoRequest());
    registerFallbackValue(proto.DefinirIaDosContatosEmLoteRequest());
    registerFallbackValue(proto.DefinirListaBrancaDoContatoRequest());
  });
  setUp(() => client = _MockAdminClient());
  tearDown(() => getIt.reset());

  Contato contatoCom({
    String nomeContato = '',
    String nomePerfilWhatsapp = '',
    String telefone = '',
    bool ativo = true,
  }) => Contato(
    id: 1,
    telefone: telefone,
    nomeContato: nomeContato,
    nomePerfilWhatsapp: nomePerfilWhatsapp,
    email: '',
    ativo: ativo,
    ultimaInteracao: DateTime.now(),
    cadastradoEm: DateTime.now(),
  );

  group('nome de exibição', () {
    test('o cadastro ganha do perfil do WhatsApp', () {
      // Quem cadastrou o contato escolheu aquele nome de propósito; o perfil
      // do WhatsApp é o que a própria pessoa pôs, e muda sem aviso.
      expect(
        contatoCom(
          nomeContato: 'Maria Silva',
          nomePerfilWhatsapp: 'Mari 💜',
        ).exibicao,
        'Maria Silva',
      );
    });

    test('sem cadastro, o perfil do WhatsApp serve', () {
      expect(
        contatoCom(nomePerfilWhatsapp: 'Mari 💜', telefone: '5511999').exibicao,
        'Mari 💜',
      );
    });

    test('sem nome nenhum, o telefone é melhor que linha em branco', () {
      final c = contatoCom(telefone: '5511999998888');
      expect(c.exibicao, '5511999998888');
      expect(c.semNome, isTrue);
    });

    test('nome só com espaço não conta como nome', () {
      // Espaço em branco passa em `isNotEmpty` e deixaria a linha aparentemente
      // vazia na lista.
      expect(
        contatoCom(nomeContato: '   ', telefone: '551199').exibicao,
        '551199',
      );
    });

    test('sem nome e sem telefone ainda rende alguma coisa na tela', () {
      expect(contatoCom().exibicao, 'Sem identificação');
    });

    test('contato com cadastro não é marcado como pendente', () {
      expect(contatoCom(nomeContato: 'Maria').semNome, isFalse);
      expect(contatoCom(nomePerfilWhatsapp: 'Mari').semNome, isFalse);
    });
  });

  group('ContatosPage', () {
    void registrar({List<String>? escopos}) {
      getIt.registerSingleton<ContatosController>(
        ContatosController(
          listar: ListarContatosUsecase(
            repository: ListarContatosRepository(
              datasource: ListarContatosDatasource(client: client),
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
      final auth = _MockAuthService();
      when(() => auth.currentSession).thenReturn(
        escopos == null
            ? null
            : Session(
                accessToken: 'a',
                refreshToken: 'r',
                expiresAt: DateTime(2030),
                tenantId: 't-1',
                scopes: escopos,
                isSuperuser: false,
              ),
      );
      getIt.registerSingleton<AuthService>(auth);
    }

    void responde(List<proto.MyContato> contatos) {
      when(() => client.listMyContatos(any())).thenAnswer(
        (_) => respostaGrpc(proto.ListMyContatosResponse(contatos: contatos)),
      );
    }

    proto.MyContato pb({
      int id = 1,
      String nome = '',
      String perfil = '',
      String telefone = '',
      bool ativo = true,
      int diasAtras = 0,
      String fotoUrl = '',
      bool? iaAtiva,
      String miniaturaUrl = '',
      bool? naListaBranca,
    }) => proto.MyContato(
      id: id,
      fotoUrl: fotoUrl,
      iaAtiva: iaAtiva,
      naListaBranca: naListaBranca,
      miniaturaUrl: miniaturaUrl,
      telefone: telefone,
      nomeContato: nome,
      nomePerfilWhatsapp: perfil,
      ativo: ativo,
      ultimaInteracao: Int64(
        DateTime.now()
            .subtract(Duration(days: diasAtras))
            .millisecondsSinceEpoch,
      ),
    );

    Future<void> montar(WidgetTester tester) async {
      tester.view.physicalSize = const Size(1400, 1600);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.resetPhysicalSize);
      final router = GoRouter(
        initialLocation: '/',
        routes: [GoRoute(path: '/', builder: (_, _) => const ContatosPage())],
      );
      addTearDown(router.dispose);
      await tester.pumpWidget(MaterialApp.router(routerConfig: router));
      await tester.pump();
    }

    /// F5 (plano 47).
    void registrarJuncao({List<proto.SugestaoDeUniao> duplicados = const []}) {
      when(() => client.listarSugestoesDeUniao(any())).thenAnswer(
        (_) => respostaGrpc(
          proto.ListarSugestoesDeUniaoResponse(itens: duplicados),
        ),
      );
      getIt.registerSingleton<JuncaoDeContatos>(juncaoCom(client));
    }

    testWidgets('F5: a faixa de duplicados só aparece quando há algum', (
      tester,
    ) async {
      responde([pb(nome: 'Ana', telefone: '5511999998888')]);
      registrar(escopos: ['clientes:write', 'operacional:admin']);
      registrarJuncao(
        duplicados: [
          proto.SugestaoDeUniao(
            a: proto.ContatoDaUniao(id: 1, nome: 'Ana'),
            b: proto.ContatoDaUniao(id: 2, nome: 'Ana'),
            motivos: ['mesmo_nome'],
          ),
        ],
      );
      await montar(tester);
      await tester.pumpAndSettle();

      expect(find.textContaining('Possíveis duplicados: 1'), findsOneWidget);
      await tester.tap(
        find.descendant(
          of: find.byKey(const ValueKey('faixa-duplicados')),
          matching: find.text('Revisar'),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('duplicado-1-2')), findsOneWidget);
    });

    testWidgets('F5: no teto do servidor, a faixa diz "ou mais"', (
      tester,
    ) async {
      responde([pb(nome: 'Ana', telefone: '5511999998888')]);
      registrar(escopos: ['clientes:write', 'operacional:admin']);
      registrarJuncao(
        duplicados: List.filled(50, proto.SugestaoDeUniao()),
      );
      await montar(tester);
      await tester.pumpAndSettle();

      expect(find.textContaining('50 ou mais'), findsOneWidget);
    });

    testWidgets('F5: marcar dois contatos abre a prévia da junção', (
      tester,
    ) async {
      responde([
        pb(nome: 'Ana', telefone: '5511999998888'),
        pb(id: 2, nome: 'Ana Trabalho', telefone: '5511777776666'),
      ]);
      when(
        () => client.preverUniaoDeContatos(any()),
      ).thenAnswer((_) => respostaGrpc(proto.PreverUniaoDeContatosResponse()));
      registrar(escopos: ['clientes:write', 'operacional:admin']);
      registrarJuncao();
      await montar(tester);
      await tester.pumpAndSettle();

      await tester.tap(find.byKey(const ValueKey('juntar-1')));
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('faixa-juntar')), findsOneWidget);
      verifyNever(() => client.preverUniaoDeContatos(any()));

      await tester.tap(find.byKey(const ValueKey('juntar-2')));
      await tester.pumpAndSettle();
      final pedido =
          verify(() => client.preverUniaoDeContatos(captureAny()))
                  .captured
                  .first
              as proto.PreverUniaoDeContatosRequest;
      expect({pedido.principalId, pedido.unidoId}, {1, 2});
    });

    testWidgets('F5: sem operacional:admin a junção não aparece', (
      tester,
    ) async {
      responde([pb(nome: 'Ana', telefone: '5511999998888')]);
      registrar(escopos: ['clientes:write']);
      registrarJuncao();
      await montar(tester);
      await tester.pumpAndSettle();

      expect(find.byKey(const ValueKey('juntar-1')), findsNothing);
      expect(find.byKey(const ValueKey('juncoes')), findsNothing);
      verifyNever(() => client.listarSugestoesDeUniao(any()));
    });

    testWidgets('lista os contatos', (tester) async {
      responde([
        pb(nome: 'Maria Silva', telefone: '5511999998888'),
        pb(id: 2, perfil: 'João', telefone: '5511777776666', diasAtras: 40),
      ]);
      registrar();

      await montar(tester);
      await tester.pumpAndSettle();

      expect(find.text('Maria Silva'), findsOneWidget);
      expect(find.text('João'), findsOneWidget);
      expect(find.text('hoje'), findsOneWidget);
      expect(find.text('há 1 meses'), findsOneWidget);
    });

    // A lista usa o mesmo avatar do quadro: foto quando o servidor tem uma,
    // iniciais quando não. Em teste o `Image.network` sempre falha (o
    // `HttpClient` do binding devolve 400) e cai nas iniciais.
    testWidgets('lista mostra o avatar do contato, com ou sem foto', (
      tester,
    ) async {
      const foto =
          'https://r2.exemplo/contatos/1/avatar-aaaa1111.jpg?X-Amz-Signature=1';
      responde([
        pb(nome: 'Maria Silva', telefone: '5511999998888', fotoUrl: foto),
        pb(id: 2, perfil: 'João Souza', telefone: '5511777776666'),
      ]);
      registrar();

      await montar(tester);
      await tester.pumpAndSettle();

      final avatares = tester
          .widgetList<AvatarDoContato>(find.byType(AvatarDoContato))
          .toList();
      expect(avatares, hasLength(2));
      expect(avatares.first.fotoUrl, foto);
      expect(avatares.last.fotoUrl, isEmpty);
      // Sem foto (ou foto que não abre): as iniciais do nome.
      expect(find.text('JS'), findsOneWidget);
      expect(find.text('MS'), findsOneWidget);
    });

    // F1 — a URL assinada vence em 1 h: a foto que não abre pede a lista de
    // novo (URLs novas), uma vez só, mesmo com várias falhando juntas e mesmo
    // que a URL nova também falhe (em teste o `Image.network` sempre falha).
    testWidgets('foto que não abre recarrega a lista uma vez, sem laço', (
      tester,
    ) async {
      responde([
        pb(
          nome: 'Maria Silva',
          fotoUrl:
              'https://r2.exemplo/contatos/1/avatar-a.jpg?X-Amz-Signature=1',
        ),
        pb(
          id: 2,
          nome: 'João Souza',
          fotoUrl:
              'https://r2.exemplo/contatos/2/avatar-b.jpg?X-Amz-Signature=2',
        ),
      ]);
      registrar();

      await montar(tester);
      await tester.pumpAndSettle();
      await tester.pump(const Duration(seconds: 1));
      await tester.pumpAndSettle();

      final enviados = verify(() => client.listMyContatos(captureAny()))
          .captured
          .cast<proto.ListMyContatosRequest>();
      // Uma na montagem e uma pela foto vencida; a segunda falha (URL nova
      // que também não abre) fica nas iniciais.
      expect(enviados, hasLength(2));
      expect(find.text('MS'), findsOneWidget);
      expect(find.text('JS'), findsOneWidget);
    });

    // F3 — interruptor da IA por contato.
    group('IA do contato', () {
      Finder interruptor(int id) => find.byKey(ValueKey('ia-contato-$id'));

      testWidgets('a linha mostra o estado e desliga com um toque', (
        tester,
      ) async {
        responde([
          pb(id: 1, nome: 'Maria', iaAtiva: true),
          pb(id: 2, nome: 'João', iaAtiva: false),
        ]);
        when(() => client.definirIaDoContato(any())).thenAnswer(
          (_) => respostaGrpc(proto.SimpleOkResponse(sucesso: true)),
        );
        registrar();

        await montar(tester);
        await tester.pumpAndSettle();

        expect(tester.widget<Switch>(interruptor(1)).value, isTrue);
        expect(tester.widget<Switch>(interruptor(2)).value, isFalse);

        await tester.tap(interruptor(1));
        await tester.pumpAndSettle();

        final enviado =
            verify(() => client.definirIaDoContato(captureAny()))
                    .captured
                    .single
                as proto.DefinirIaDoContatoRequest;
        expect(enviado.id, 1);
        expect(enviado.habilitado, isFalse);
        expect(tester.widget<Switch>(interruptor(1)).value, isFalse);
        // Não recarrega a lista: só a montagem a pediu.
        verify(() => client.listMyContatos(any())).called(1);
      });

      testWidgets('erro do servidor devolve o interruptor e avisa', (
        tester,
      ) async {
        responde([pb(id: 1, nome: 'Maria', iaAtiva: true)]);
        when(() => client.definirIaDoContato(any())).thenAnswer(
          (_) => falhaGrpc(proto.GrpcError.permissionDenied('sem escopo')),
        );
        registrar();

        await montar(tester);
        await tester.pumpAndSettle();
        await tester.tap(interruptor(1));
        await tester.pumpAndSettle();

        expect(tester.widget<Switch>(interruptor(1)).value, isTrue);
        // Falta de permissão de escrita tem texto próprio (a pessoa vê os
        // contatos; o que falta é poder alterar).
        expect(
          find.text('Você não tem permissão para desligar a IA dos contatos.'),
          findsOneWidget,
        );
        // Sem detalhe técnico: a mensagem é a da feature, não a do gRPC.
        expect(find.textContaining('sem escopo'), findsNothing);
      });

      testWidgets('sem clientes:write não há interruptor, só o estado', (
        tester,
      ) async {
        responde([pb(id: 1, nome: 'Maria', iaAtiva: false)]);
        registrar(escopos: const ['clientes:read']);

        await montar(tester);
        await tester.pumpAndSettle();

        expect(find.byType(Switch), findsNothing);
        expect(
          find.byKey(const ValueKey('ia-somente-leitura-1')),
          findsOneWidget,
        );
      });

      test('servidor sem o campo vale como IA ligada', () async {
        responde([pb(nome: 'Maria')]);

        final contatos = await ListarContatosDatasource(client: client)(
          const ListarContatosParameters(),
        );

        expect(contatos.contatos.single.iaAtiva, isTrue);
      });
    });

    // A2 (plano 44) — lista branca a partir da linha do contato.
    group('lista branca (A2)', () {
      Finder botao(int id) => find.byKey(ValueKey('lista-branca-$id'));
      Finder interruptor(int id) => find.byKey(ValueKey('ia-contato-$id'));

      void listaResponde({
        bool naListaAtual = false,
        int abertos = 0,
        Object? falhaNaConfirmacao,
      }) {
        when(() => client.definirListaBrancaDoContato(any())).thenAnswer((inv) {
          final req =
              inv.positionalArguments.first
                  as proto.DefinirListaBrancaDoContatoRequest;
          if (req.simulacao) {
            return respostaGrpc(
              proto.DefinirListaBrancaDoContatoResponse(
                naLista: naListaAtual,
                atendimentosAbertos: abertos,
              ),
            );
          }
          if (falhaNaConfirmacao != null) {
            return falhaGrpc(falhaNaConfirmacao as proto.GrpcError);
          }
          return respostaGrpc(
            proto.DefinirListaBrancaDoContatoResponse(
              naLista: req.naLista,
              atendimentosAbertos: abertos,
              alterado: true,
            ),
          );
        });
      }

      testWidgets('o selo aparece e o interruptor de IA fica desabilitado', (
        tester,
      ) async {
        responde([
          pb(id: 1, nome: 'Maria', iaAtiva: true, naListaBranca: true),
          pb(id: 2, nome: 'João', iaAtiva: true),
        ]);
        registrar();

        await montar(tester);
        await tester.pumpAndSettle();

        expect(
          find.byKey(const ValueKey('selo-lista-branca-1')),
          findsOneWidget,
        );
        expect(find.byKey(const ValueKey('selo-lista-branca-2')), findsNothing);
        expect(tester.widget<Switch>(interruptor(1)).onChanged, isNull);
        expect(tester.widget<Switch>(interruptor(2)).onChanged, isNotNull);
        expect(
          find.byTooltip('Na lista branca: o sistema ignora este número'),
          findsOneWidget,
        );
      });

      testWidgets('adicionar mostra os abertos, confirma e marca a linha', (
        tester,
      ) async {
        responde([pb(id: 1, nome: 'Maria', iaAtiva: true)]);
        listaResponde(abertos: 2);
        registrar();

        await montar(tester);
        await tester.pumpAndSettle();
        await tester.tap(botao(1));
        await tester.pumpAndSettle();

        expect(
          find.byKey(const ValueKey('texto-lista-branca')),
          findsOneWidget,
        );
        expect(
          find.text('2 atendimentos abertos continuam no quadro.'),
          findsOneWidget,
        );

        await tester.tap(find.byKey(const ValueKey('confirmar-lista-branca')));
        await tester.pumpAndSettle();

        final pedidos = verify(
          () => client.definirListaBrancaDoContato(captureAny()),
        ).captured.cast<proto.DefinirListaBrancaDoContatoRequest>();
        expect(pedidos, hasLength(2));
        expect(pedidos.first.simulacao, isTrue);
        expect(pedidos.last.simulacao, isFalse);
        expect(pedidos.last.contatoId, 1);
        expect(pedidos.last.naLista, isTrue);
        expect(find.byType(AlertDialog), findsNothing);
        expect(
          find.byKey(const ValueKey('selo-lista-branca-1')),
          findsOneWidget,
        );
        expect(tester.widget<Switch>(interruptor(1)).onChanged, isNull);
        // Não recarrega a lista: atualização otimista.
        verify(() => client.listMyContatos(any())).called(1);
      });

      testWidgets('erro na confirmação devolve a linha e mostra o erro', (
        tester,
      ) async {
        responde([pb(id: 1, nome: 'Maria', iaAtiva: true)]);
        listaResponde(
          falhaNaConfirmacao: proto.GrpcError.unavailable('fora do ar'),
        );
        registrar();

        await montar(tester);
        await tester.pumpAndSettle();
        await tester.tap(botao(1));
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const ValueKey('confirmar-lista-branca')));
        await tester.pumpAndSettle();

        expect(find.byKey(const ValueKey('erro-lista-branca')), findsOneWidget);
        expect(find.textContaining('fora do ar'), findsNothing);
        await tester.tap(find.text('Fechar'));
        await tester.pumpAndSettle();
        expect(find.byKey(const ValueKey('selo-lista-branca-1')), findsNothing);
        expect(tester.widget<Switch>(interruptor(1)).onChanged, isNotNull);
      });

      testWidgets('retirar explica que a IA volta como estava', (tester) async {
        responde([
          pb(id: 1, nome: 'Maria', iaAtiva: false, naListaBranca: true),
        ]);
        listaResponde(naListaAtual: true);
        registrar();

        await montar(tester);
        await tester.pumpAndSettle();
        expect(find.byTooltip('Retirar da lista branca'), findsOneWidget);
        await tester.tap(botao(1));
        await tester.pumpAndSettle();

        expect(find.textContaining('(desligada)'), findsOneWidget);
        await tester.tap(find.byKey(const ValueKey('confirmar-lista-branca')));
        await tester.pumpAndSettle();
        expect(find.byKey(const ValueKey('selo-lista-branca-1')), findsNothing);
      });

      testWidgets('sem operacional:admin não há botão, só o selo', (
        tester,
      ) async {
        responde([pb(id: 1, nome: 'Maria', naListaBranca: true)]);
        registrar(escopos: const ['clientes:read', 'clientes:write']);

        await montar(tester);
        await tester.pumpAndSettle();

        expect(botao(1), findsNothing);
        expect(
          find.byKey(const ValueKey('selo-lista-branca-1')),
          findsOneWidget,
        );
      });

      test('servidor sem o campo vale como fora da lista', () async {
        responde([pb(nome: 'Maria')]);

        final contatos = await ListarContatosDatasource(client: client)(
          const ListarContatosParameters(),
        );

        expect(contatos.contatos.single.naListaBranca, isFalse);
      });
    });

    // F6 — ativar/desativar a IA de todos, em dois passos.
    group('IA de todos (F6)', () {
      proto.DefinirIaDosContatosEmLoteResponse lote({
        required bool simulacao,
        bool aplicado = false,
        int aAlterar = 3,
        int jaNoEstado = 5,
        int inativos = 2,
        int naListaBranca = 0,
      }) => proto.DefinirIaDosContatosEmLoteResponse(
        simulacao: simulacao,
        aplicado: aplicado,
        totalNoFiltro: aAlterar + jaNoEstado + naListaBranca,
        aAlterar: aAlterar,
        jaNoEstado: jaNoEstado,
        ignoradosInativos: inativos,
        naListaBranca: naListaBranca,
      );

      /// Responde a simulação com [simulado] e a confirmação com [confirmado].
      void loteResponde(
        proto.DefinirIaDosContatosEmLoteResponse simulado,
        proto.DefinirIaDosContatosEmLoteResponse confirmado,
      ) {
        when(() => client.definirIaDosContatosEmLote(any())).thenAnswer((inv) {
          final req =
              inv.positionalArguments.first
                  as proto.DefinirIaDosContatosEmLoteRequest;
          return respostaGrpc(req.simulacao ? simulado : confirmado);
        });
      }

      Future<void> abrirMenu(WidgetTester tester, String item) async {
        await tester.tap(find.byKey(const ValueKey('menu-ia-em-lote')));
        await tester.pumpAndSettle();
        await tester.tap(find.text(item).last);
        await tester.pump();
      }

      testWidgets('desativar conta, confirma com o número e recarrega', (
        tester,
      ) async {
        responde([pb(nome: 'Maria')]);
        loteResponde(
          lote(simulacao: true),
          lote(simulacao: false, aplicado: true),
        );
        registrar();
        await montar(tester);
        await tester.pumpAndSettle();

        await abrirMenu(tester, 'Desativar IA de todos');
        await tester.pumpAndSettle();

        expect(find.text('Desligar a IA de 3 contatos?'), findsOneWidget);
        expect(
          find.text('5 contatos já estão com a IA desligada.'),
          findsOneWidget,
        );
        expect(find.text('2 inativos ficam de fora.'), findsOneWidget);
        expect(find.text('Desligar a IA de 3 contatos'), findsOneWidget);

        await tester.tap(find.byKey(const ValueKey('confirmar-ia-em-lote')));
        await tester.pumpAndSettle();

        final pedidos = verify(
          () => client.definirIaDosContatosEmLote(captureAny()),
        ).captured.cast<proto.DefinirIaDosContatosEmLoteRequest>();
        expect(pedidos, hasLength(2));
        expect(pedidos.first.simulacao, isTrue);
        expect(pedidos.first.habilitado, isFalse);
        expect(pedidos.last.simulacao, isFalse);
        expect(pedidos.last.esperado, 3);
        expect(find.byType(AlertDialog), findsNothing);
        expect(find.text('IA desligada para 3 contatos'), findsOneWidget);
        // Montagem + recarga depois de aplicar.
        verify(() => client.listMyContatos(any())).called(2);
      });

      testWidgets('quem está na lista branca aparece como "de fora"', (
        tester,
      ) async {
        responde([pb(nome: 'Maria')]);
        loteResponde(
          lote(simulacao: true, naListaBranca: 4),
          lote(simulacao: false, aplicado: true, naListaBranca: 4),
        );
        registrar();
        await montar(tester);
        await tester.pumpAndSettle();

        await abrirMenu(tester, 'Ativar IA de todos');
        await tester.pumpAndSettle();

        expect(find.text('4 na lista branca ficam de fora.'), findsOneWidget);
      });

      testWidgets('contagem que mudou mantém o diálogo com o número novo', (
        tester,
      ) async {
        responde([pb(nome: 'Maria')]);
        loteResponde(
          lote(simulacao: true),
          lote(simulacao: false, aplicado: false, aAlterar: 4),
        );
        registrar();
        await montar(tester);
        await tester.pumpAndSettle();

        await abrirMenu(tester, 'Ativar IA de todos');
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const ValueKey('confirmar-ia-em-lote')));
        await tester.pumpAndSettle();

        expect(find.byType(AlertDialog), findsOneWidget);
        expect(find.byKey(const ValueKey('contagem-mudou')), findsOneWidget);
        expect(find.text('Ligar a IA de 4 contatos'), findsOneWidget);
        // Nada aplicado: a lista não foi recarregada.
        verify(() => client.listMyContatos(any())).called(1);
      });

      testWidgets('nada a mudar não pede confirmação', (tester) async {
        responde([pb(nome: 'Maria')]);
        loteResponde(
          lote(simulacao: true, aAlterar: 0),
          lote(simulacao: false, aplicado: true, aAlterar: 0),
        );
        registrar();
        await montar(tester);
        await tester.pumpAndSettle();

        await abrirMenu(tester, 'Desativar IA de todos');
        await tester.pumpAndSettle();

        expect(find.byKey(const ValueKey('nada-a-mudar')), findsOneWidget);
        expect(
          find.byKey(const ValueKey('confirmar-ia-em-lote')),
          findsNothing,
        );
        expect(find.text('Fechar'), findsOneWidget);
      });

      testWidgets('acima do teto mostra o pedido para refinar a busca', (
        tester,
      ) async {
        responde([pb(nome: 'Maria')]);
        when(() => client.definirIaDosContatosEmLote(any())).thenAnswer(
          (_) => falhaGrpc(
            proto.GrpcError.failedPrecondition(
              'São mais de 5000 contatos: refine a busca',
            ),
          ),
        );
        registrar();
        await montar(tester);
        await tester.pumpAndSettle();

        await abrirMenu(tester, 'Desativar IA de todos');
        await tester.pumpAndSettle();

        expect(find.textContaining('refine a busca'), findsOneWidget);
        expect(
          find.byKey(const ValueKey('confirmar-ia-em-lote')),
          findsNothing,
        );
      });

      testWidgets('com busca, o menu diz que vale para a busca', (
        tester,
      ) async {
        responde([pb(nome: 'Maria')]);
        loteResponde(lote(simulacao: true), lote(simulacao: false));
        registrar();
        await montar(tester);
        await tester.pumpAndSettle();
        await tester.enterText(find.byType(TextField), 'maria');
        await tester.pump(const Duration(milliseconds: 500));
        await tester.pumpAndSettle();

        await abrirMenu(tester, 'Desativar IA de todos desta busca');
        await tester.pumpAndSettle();

        final pedido =
            verify(() => client.definirIaDosContatosEmLote(captureAny()))
                    .captured
                    .first
                as proto.DefinirIaDosContatosEmLoteRequest;
        expect(pedido.busca, 'maria');
      });

      testWidgets('sem clientes:write não há menu', (tester) async {
        responde([pb(nome: 'Maria')]);
        registrar(escopos: const ['clientes:read']);
        await montar(tester);
        await tester.pumpAndSettle();

        expect(find.byKey(const ValueKey('menu-ia-em-lote')), findsNothing);
      });
    });

    // F4 — miniatura da última imagem do contato na lista.
    testWidgets('miniatura aparece quando há imagem e some quando não há', (
      tester,
    ) async {
      responde([
        pb(
          id: 1,
          nome: 'Com Imagem',
          miniaturaUrl:
              'https://r2.exemplo/media/t/1/image/a?X-Amz-Signature=1',
        ),
        pb(id: 2, nome: 'Sem Imagem'),
      ]);
      registrar();

      await montar(tester);
      await tester.pumpAndSettle();

      expect(find.byKey(const ValueKey('miniatura-1')), findsOneWidget);
      // Miniatura ausente: nada na linha (nem espaço reservado).
      expect(find.byKey(const ValueKey('miniatura-2')), findsNothing);
      // Em teste o `Image.network` falha: a miniatura some sem ícone de erro.
      expect(find.byIcon(Icons.broken_image), findsNothing);
    });

    test('a URL da miniatura vem do servidor para o modelo', () async {
      responde([pb(nome: 'Maria', miniaturaUrl: 'https://r2.exemplo/m.jpg')]);

      final contatos = await ListarContatosDatasource(client: client)(
        const ListarContatosParameters(),
      );

      expect(contatos.contatos.single.miniaturaUrl, 'https://r2.exemplo/m.jpg');
    });

    test('a URL da foto vem do servidor para o modelo', () async {
      responde([pb(nome: 'Maria', fotoUrl: 'https://r2.exemplo/a.jpg')]);

      final contatos = await ListarContatosDatasource(client: client)(
        const ListarContatosParameters(),
      );

      expect(contatos.contatos.single.fotoUrl, 'https://r2.exemplo/a.jpg');
    });

    testWidgets('contato só com número é marcado como pendente', (
      tester,
    ) async {
      responde([pb(telefone: '5511999998888')]);
      registrar();

      await montar(tester);
      await tester.pumpAndSettle();

      expect(find.text('Sem cadastro'), findsOneWidget);
    });

    testWidgets('contato inativo mostra o estado, não a pendência', (
      tester,
    ) async {
      responde([pb(telefone: '5511999998888', ativo: false)]);
      registrar();

      await montar(tester);
      await tester.pumpAndSettle();

      expect(find.text('Inativo'), findsOneWidget);
      expect(find.text('Sem cadastro'), findsNothing);
    });

    testWidgets('conta sem contato nenhum explica de onde eles vêm', (
      tester,
    ) async {
      responde([]);
      registrar();

      await montar(tester);
      await tester.pumpAndSettle();

      expect(find.text('Nenhum contato ainda'), findsOneWidget);
    });

    testWidgets('a busca vai ao servidor, uma vez só, depois da pausa', (
      tester,
    ) async {
      // Sem o atraso, digitar dez letras dispararia dez varreduras no banco e
      // a última resposta nem seria necessariamente a que fica na tela.
      responde([pb(nome: 'Maria Silva')]);
      registrar();

      await montar(tester);
      await tester.pumpAndSettle();

      await tester.enterText(find.byType(TextField), 'mar');
      await tester.pump(const Duration(milliseconds: 100));
      await tester.enterText(find.byType(TextField), 'maria');
      await tester.pump(const Duration(milliseconds: 500));
      await tester.pumpAndSettle();

      final enviados = verify(() => client.listMyContatos(captureAny()))
          .captured
          .cast<proto.ListMyContatosRequest>();
      // Uma na montagem, uma da busca — o 'mar' intermediário foi descartado.
      expect(enviados, hasLength(2));
      expect(enviados.last.busca, 'maria');
    });

    testWidgets('rolar até o fim pede a página seguinte e soma à lista', (
      tester,
    ) async {
      registrar();
      final agora = Int64(DateTime.now().millisecondsSinceEpoch);
      proto.MyContato linha(int id) => proto.MyContato(
        id: id,
        nomeContato: 'Pessoa $id',
        ativo: true,
        ultimaInteracao: agora,
        cadastradoEm: agora,
      );
      when(() => client.listMyContatos(any())).thenAnswer((inv) {
        final req =
            inv.positionalArguments.single as proto.ListMyContatosRequest;
        return respostaGrpc(
          req.cursor.isEmpty
              ? proto.ListMyContatosResponse(
                  contatos: [for (var i = 1; i <= 50; i++) linha(i)],
                  proximoCursor: 'pagina-2',
                  total: Int64(52),
                )
              : proto.ListMyContatosResponse(
                  // A 3 recebeu mensagem durante a rolagem e veio de novo.
                  contatos: [linha(51), linha(52), linha(3)],
                  total: Int64(52),
                ),
        );
      });
      await montar(tester);
      await tester.pumpAndSettle();

      expect(find.text('52 contatos'), findsOneWidget);
      final controller = getIt<ContatosController>();
      await tester.scrollUntilVisible(
        find.text('Pessoa 52'),
        400,
        scrollable: find.byType(Scrollable).last,
      );
      await tester.pumpAndSettle();

      final ids = switch (controller.state) {
        SuccessState(:final data) => [for (final c in data) c.id],
        _ => const <int>[],
      };
      expect(ids, [for (var i = 1; i <= 52; i++) i]);
      expect(controller.temMais, isFalse);
    });

    testWidgets('a linha mostra cargo, quantos números e a observação', (
      tester,
    ) async {
      registrar();
      final agora = Int64(DateTime.now().millisecondsSinceEpoch);
      when(() => client.listMyContatos(any())).thenAnswer(
        (_) => respostaGrpc(
          proto.ListMyContatosResponse(
            contatos: [
              proto.MyContato(
                id: 1,
                nomeContato: 'Ana Exemplo',
                telefone: '5511988880001',
                cargo: 'Compras',
                empresas: [
                  proto.EmpresaDoContato(clienteId: 5, nome: 'Gráfica Exemplo'),
                ],
                observacoes: 'texto que não aparece na lista',
                ativo: true,
                ultimaInteracao: agora,
                cadastradoEm: agora,
                numeros: [
                  proto.NumeroDoContato(
                    id: 1,
                    telefone: '5511988880001',
                    principal: true,
                  ),
                  proto.NumeroDoContato(id: 2, telefone: '5511988880002'),
                  proto.NumeroDoContato(id: 3, telefone: '5511988880003'),
                ],
              ),
            ],
          ),
        ),
      );
      await montar(tester);
      await tester.pumpAndSettle();

      expect(find.text('Compras · Gráfica Exemplo'), findsOneWidget);
      expect(find.byTooltip('Vincular a cliente'), findsOneWidget);
      expect(find.text('5511988880001 +2'), findsOneWidget);
      expect(find.byKey(const ValueKey('tem-observacao-1')), findsOneWidget);
      expect(find.textContaining('texto que não aparece'), findsNothing);
    });

    testWidgets('sem clientes:write a linha não oferece vincular', (
      tester,
    ) async {
      registrar(escopos: ['clientes:read']);
      responde([pb(nome: 'Ana', telefone: '5511988880001')]);
      await montar(tester);
      await tester.pumpAndSettle();

      expect(find.byTooltip('Vincular a cliente'), findsNothing);
      expect(find.byTooltip('Ver cadastro'), findsOneWidget);
    });

    testWidgets('busca sem resultado diz que foi o filtro', (tester) async {
      // Confundir "nada encontrado" com "conta vazia" mandaria a pessoa
      // procurar defeito onde só há filtro.
      responde([]);
      registrar();

      await montar(tester);
      await tester.pumpAndSettle();

      await tester.enterText(find.byType(TextField), 'zzz');
      await tester.pump(const Duration(milliseconds: 500));
      await tester.pumpAndSettle();

      expect(find.text('Nada encontrado'), findsOneWidget);
      expect(find.textContaining('"zzz"'), findsOneWidget);
    });

    testWidgets('recarregar mantém o filtro digitado', (tester) async {
      responde([pb(nome: 'Maria Silva')]);
      registrar();

      await montar(tester);
      await tester.pumpAndSettle();

      await tester.enterText(find.byType(TextField), 'maria');
      await tester.pump(const Duration(milliseconds: 500));
      await tester.pumpAndSettle();

      await tester.tap(find.byTooltip('Recarregar'));
      await tester.pumpAndSettle();

      final enviados = verify(() => client.listMyContatos(captureAny()))
          .captured
          .cast<proto.ListMyContatosRequest>();
      expect(enviados.last.busca, 'maria');
    });

    testWidgets('erro do servidor vira tela de erro', (tester) async {
      when(
        () => client.listMyContatos(any()),
      ).thenAnswer((_) => falhaGrpc(proto.GrpcError.unavailable('fora do ar')));
      registrar();

      await montar(tester);
      await tester.pumpAndSettle();

      expect(find.textContaining('Não foi possível'), findsOneWidget);
    });

    test('sessão expirada é distinguida de servidor fora do ar', () async {
      when(() => client.listMyContatos(any())).thenAnswer(
        (_) => falhaGrpc(proto.GrpcError.unauthenticated('expirou')),
      );

      final res = await ListarContatosUsecase(
        repository: ListarContatosRepository(
          datasource: ListarContatosDatasource(client: client),
        ),
      )(const ListarContatosParameters());

      expect((res as Failure).error, isA<ContatosSessaoExpirada>());
    });
  });

  // C4 — cadastrar contato sem esperar mensagem.
  group('cadastro de contato', () {
    setUpAll(() {
      registerFallbackValue(proto.CreateMyContatoRequest());
      registerFallbackValue(proto.UpdateMyContatoRequest());
      registerFallbackValue(proto.DefinirMyContatoAtivoRequest());
    });

    CriarContatoUsecase criar() => CriarContatoUsecase(
      repository: CriarContatoRepository(
        datasource: CriarContatoDatasource(client: client),
      ),
    );

    AtualizarContatoUsecase atualizar() => AtualizarContatoUsecase(
      repository: AtualizarContatoRepository(
        datasource: AtualizarContatoDatasource(client: client),
      ),
    );

    test(
      'o telefone volta do servidor normalizado, não como foi digitado',
      () async {
        // Quem digita "(11) 99999-8888" precisa VER em que número o cadastro
        // ficou: é esse formato que a ingestão grava, e é por ele que a
        // conversa que chegar pelo WhatsApp vai casar com este contato.
        when(() => client.createMyContato(any())).thenAnswer(
          (_) => respostaGrpc(
            proto.MyContatoResponse(
              contato: proto.MyContato(
                id: 7,
                telefone: '5511999998888',
                nomeContato: 'Maria',
              ),
            ),
          ),
        );

        final res = await criar()(
          const CriarContatoParameters(
            telefone: '(11) 99999-8888',
            nomeContato: 'Maria',
          ),
        );

        expect((res as Success).value.telefone, '5511999998888');
        final enviado =
            verify(() => client.createMyContato(captureAny())).captured.single
                as proto.CreateMyContatoRequest;
        // O cliente NÃO normaliza: dois lugares decidindo o formato acabariam
        // discordando, e o servidor é quem grava.
        expect(enviado.telefone, '(11) 99999-8888');
      },
    );

    test(
      'telefone repetido vira conflito com a mensagem do servidor',
      () async {
        when(() => client.createMyContato(any())).thenAnswer(
          (_) => falhaGrpc(
            proto.GrpcError.alreadyExists(
              'já existe um contato com este telefone',
            ),
          ),
        );

        final res = await criar()(
          const CriarContatoParameters(telefone: '11999998888'),
        );

        final erro = (res as Failure).error;
        expect(erro, isA<ContatoEmConflito>());
        // A mensagem é do servidor porque só ele sabe qual conflito é.
        expect(erro.message, contains('já existe'));
      },
    );

    test('telefone recusado explica o que corrigir', () async {
      when(() => client.createMyContato(any())).thenAnswer(
        (_) => falhaGrpc(
          proto.GrpcError.invalidArgument(
            'informe um telefone com DDD, por exemplo 11 99999-8888',
          ),
        ),
      );

      final res = await criar()(const CriarContatoParameters(telefone: '999'));

      final erro = (res as Failure).error;
      expect(erro, isA<ContatoInvalido>());
      expect(erro.message, contains('DDD'));
    });

    test(
      'troca de telefone barrada pelo histórico chega como conflito',
      () async {
        // O servidor recusa quando o contato já conversou: o histórico está
        // amarrado ao número, e trocá-lo passaria as mensagens de uma pessoa
        // para outra.
        when(() => client.updateMyContato(any())).thenAnswer(
          (_) => falhaGrpc(
            proto.GrpcError.failedPrecondition(
              'este contato já tem 3 conversa(s) no histórico.',
            ),
          ),
        );

        final res = await atualizar()(
          const AtualizarContatoParameters(id: 1, telefone: '11888887777'),
        );

        final erro = (res as Failure).error;
        expect(erro, isA<ContatoEmConflito>());
        expect(erro.message, contains('histórico'));
      },
    );

    test('editar só o nome não manda telefone nenhum', () async {
      // Reenviar o número atual faria a recusa por histórico aparecer em toda
      // edição de nome — o campo vazio é "não mexe".
      when(
        () => client.updateMyContato(any()),
      ).thenAnswer((_) => respostaGrpc(proto.SimpleOkResponse(sucesso: true)));

      await atualizar()(
        const AtualizarContatoParameters(id: 1, nomeContato: 'Maria Silva'),
      );

      final enviado =
          verify(() => client.updateMyContato(captureAny())).captured.single
              as proto.UpdateMyContatoRequest;
      expect(enviado.telefone, isEmpty);
      expect(enviado.nomeContato, 'Maria Silva');
      // F0 (plano 47): o que a tela não conhece não viaja, senão o servidor
      // entende como "apagar".
      expect(enviado.hasCargo(), isFalse);
      expect(enviado.hasSegmento(), isFalse);
      expect(enviado.hasObservacoes(), isFalse);
    });
  });
}
