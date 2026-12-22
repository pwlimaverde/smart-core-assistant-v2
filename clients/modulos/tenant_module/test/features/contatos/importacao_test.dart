import 'dart:convert';
import 'dart:typed_data';

import 'package:api_client/api_client.dart' as proto;
import 'package:api_client/testing.dart';
import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:login_module/login_module.dart';
import 'package:mocktail/mocktail.dart';
import 'package:tenant_module/src/features/contatos/data/datasources/contatos_datasources.dart';
import 'package:tenant_module/src/features/contatos/data/repositories/contatos_repositories.dart';
import 'package:tenant_module/src/features/contatos/domain/services/remover_fotos_vcard.dart';
import 'package:tenant_module/src/features/contatos/domain/usecases/contatos_usecases.dart';
import 'package:tenant_module/src/features/contatos/presentation/controllers/contatos_controllers.dart';
import 'package:tenant_module/src/features/contatos/presentation/pages/contatos_page.dart';
import 'package:tenant_module/src/features/contatos/presentation/widgets/dialogo_importacoes.dart';
import 'package:tenant_module/src/features/contatos/presentation/widgets/dialogo_importar_arquivo.dart';

class _MockAdminClient extends Mock implements proto.AdminServiceClient {}

class _MockAuthService extends Mock implements AuthService {}

/// D2 (plano 44) — importação de arquivo de contatos no app.
void main() {
  late _MockAdminClient client;
  final getIt = GetIt.instance;

  setUpAll(() {
    registerFallbackValue(proto.ListMyContatosRequest());
    registerFallbackValue(proto.ImportarContatosDeArquivoRequest());
    registerFallbackValue(proto.ListarImportacoesDeContatosRequest());
    registerFallbackValue(proto.DesfazerImportacaoDeContatosRequest());
  });
  setUp(() {
    client = _MockAdminClient();
    when(() => client.listMyContatos(any()))
        .thenAnswer((_) => respostaGrpc(proto.ListMyContatosResponse()));
  });
  tearDown(() => getIt.reset());

  ContatosController controlador() => ContatosController(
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
  );

  Future<void> montarDialogo(WidgetTester tester, Widget dialogo) async {
    tester.view.physicalSize = const Size(1400, 1600);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    await tester.pumpWidget(MaterialApp(home: Scaffold(body: dialogo)));
    await tester.pumpAndSettle();
  }

  proto.ImportarContatosDeArquivoResponse previa({
    bool simulacao = true,
    bool aplicado = false,
    int novos = 3,
    int nomes = 1,
    int numeros = 0,
    int aRevisar = 0,
  }) => proto.ImportarContatosDeArquivoResponse(
    simulacao: simulacao,
    aplicado: aplicado,
    formato: 'vcf',
    conteudoSha256: 'f' * 64,
    registrosNoArquivo: 4,
    numerosGerados: 5,
    contagens: proto.ContagensDeImportacao(
      novos: novos,
      nomesAAtualizar: nomes,
      semAlteracao: 1,
      semTelefone: 1,
      aAplicar: novos + nomes + numeros,
      numerosAAcrescentar: numeros,
      aRevisar: aRevisar,
      numerosIgnorados: aRevisar,
    ),
    erros: [proto.ErroDeLinha(linha: 7, motivo: 'telefone inválido')],
    totalErros: 1,
    acentosSuspeitos: 1,
    exemplosAcentos: ['JoÃ£o'],
  );

  group('remover fotos do vCard', () {
    test('tira PHOTO, LOGO e SOUND com as linhas dobradas', () {
      const vcf =
          'BEGIN:VCARD\r\n'
          'FN:Ana\r\n'
          'PHOTO;ENCODING=b;TYPE=JPEG:AAAA\r\n'
          ' BBBB\r\n'
          ' CCCC\r\n'
          'item1.LOGO;VALUE=uri:http://x\r\n'
          'TEL:11987650001\r\n'
          'SOUND:zzz\r\n'
          '\r\n'
          'END:VCARD\r\n';
      final saida = utf8.decode(
        removerFotosDoVcard(Uint8List.fromList(utf8.encode(vcf))),
      );
      expect(
        saida,
        'BEGIN:VCARD\r\nFN:Ana\r\nTEL:11987650001\r\nEND:VCARD\r\n',
      );
    });

    test('não mexe em nome que contém a palavra', () {
      const vcf = 'BEGIN:VCARD\nFN:Photo Studio\nN:Photo;;;;\nEND:VCARD\n';
      final saida = utf8.decode(
        removerFotosDoVcard(Uint8List.fromList(utf8.encode(vcf))),
      );
      expect(saida, vcf);
    });
  });

  group('diálogo de importação', () {
    testWidgets('mostra a prévia e confirma com o esperado e o hash', (
      tester,
    ) async {
      when(() => client.importarContatosDeArquivo(any())).thenAnswer((inv) {
        final req =
            inv.positionalArguments.first
                as proto.ImportarContatosDeArquivoRequest;
        return respostaGrpc(
          req.simulacao ? previa() : previa(simulacao: false, aplicado: true),
        );
      });
      final controller = controlador();
      await montarDialogo(
        tester,
        DialogoImportarArquivo(
          controller: controller,
          nomeArquivo: 'agenda.vcf',
          conteudo: Uint8List.fromList(utf8.encode('BEGIN:VCARD')),
        ),
      );

      expect(
        find.text('4 contatos do arquivo geraram 5 números.'),
        findsOneWidget,
      );
      expect(find.text('Novos: 3'), findsOneWidget);
      expect(
        find.byKey(const ValueKey('importacao-ignorados')),
        findsOneWidget,
      );
      expect(find.text('Linha 7: telefone inválido'), findsOneWidget);
      expect(find.byKey(const ValueKey('importacao-acentos')), findsOneWidget);
      expect(find.text('Importar 4 contatos'), findsOneWidget);

      await tester.tap(find.byKey(const ValueKey('confirmar-importacao')));
      await tester.pumpAndSettle();

      final pedidos = verify(
        () => client.importarContatosDeArquivo(captureAny()),
      ).captured.cast<proto.ImportarContatosDeArquivoRequest>();
      expect(pedidos, hasLength(2));
      expect(pedidos.first.simulacao, isTrue);
      expect(pedidos.first.iaAtiva, isFalse);
      expect(pedidos.last.simulacao, isFalse);
      expect(pedidos.last.esperado, 4);
      expect(pedidos.last.conteudoSha256, 'f' * 64);
      expect(pedidos.last.nomeArquivo, 'agenda.vcf');
    });

    testWidgets('contagem que mudou mantém o diálogo com a prévia nova', (
      tester,
    ) async {
      when(() => client.importarContatosDeArquivo(any())).thenAnswer((inv) {
        final req =
            inv.positionalArguments.first
                as proto.ImportarContatosDeArquivoRequest;
        return respostaGrpc(
          req.simulacao ? previa() : previa(simulacao: false, novos: 5),
        );
      });
      await montarDialogo(
        tester,
        DialogoImportarArquivo(
          controller: controlador(),
          nomeArquivo: 'agenda.vcf',
          conteudo: Uint8List(4),
        ),
      );
      await tester.tap(find.byKey(const ValueKey('confirmar-importacao')));
      await tester.pumpAndSettle();

      expect(
        find.byKey(const ValueKey('importacao-contagem-mudou')),
        findsOneWidget,
      );
      expect(find.text('Importar 6 contatos'), findsOneWidget);
    });

    testWidgets('mostra números a acrescentar e cartões a revisar', (
      tester,
    ) async {
      when(() => client.importarContatosDeArquivo(any()))
          .thenAnswer((_) => respostaGrpc(previa(numeros: 2, aRevisar: 1)));
      await montarDialogo(
        tester,
        DialogoImportarArquivo(
          controller: controlador(),
          nomeArquivo: 'agenda.vcf',
          conteudo: Uint8List(4),
        ),
      );
      expect(find.byKey(const ValueKey('importacao-numeros')), findsOneWidget);
      expect(
        find.byKey(const ValueKey('importacao-a-revisar')),
        findsOneWidget,
      );
      expect(
        find.text('Números deixados de fora: 1 na lista branca.'),
        findsOneWidget,
      );
      expect(find.text('Aplicar 6 alterações'), findsOneWidget);
    });

    testWidgets('mudar uma opção refaz a prévia', (tester) async {
      when(() => client.importarContatosDeArquivo(any()))
          .thenAnswer((_) => respostaGrpc(previa()));
      await montarDialogo(
        tester,
        DialogoImportarArquivo(
          controller: controlador(),
          nomeArquivo: 'agenda.csv',
          conteudo: Uint8List(4),
        ),
      );
      await tester.tap(
        find.byKey(const ValueKey('opcao-nao-renomear-clientes')),
      );
      await tester.pumpAndSettle();

      final pedidos = verify(
        () => client.importarContatosDeArquivo(captureAny()),
      ).captured.cast<proto.ImportarContatosDeArquivoRequest>();
      expect(pedidos, hasLength(2));
      expect(pedidos.last.simulacao, isTrue);
      expect(pedidos.last.naoRenomearDeClientes, isTrue);
    });

    testWidgets('CSV sem cabeçalho reconhecido pede as colunas', (
      tester,
    ) async {
      when(() => client.importarContatosDeArquivo(any())).thenAnswer((inv) {
        final req =
            inv.positionalArguments.first
                as proto.ImportarContatosDeArquivoRequest;
        if (!req.hasMapeamento()) {
          return respostaGrpc(
            proto.ImportarContatosDeArquivoResponse(
              simulacao: true,
              precisaMapeamento: true,
              colunas: ['col_a', 'col_b'],
              amostra: [
                proto.LinhaDeAmostra(celulas: ['Edu', '11987650010']),
              ],
            ),
          );
        }
        return respostaGrpc(previa());
      });
      await montarDialogo(
        tester,
        DialogoImportarArquivo(
          controller: controlador(),
          nomeArquivo: 'planilha.csv',
          conteudo: Uint8List(4),
        ),
      );
      expect(
        find.byKey(const ValueKey('mapeamento-de-colunas')),
        findsOneWidget,
      );
      expect(find.text('Edu  |  11987650010'), findsOneWidget);

      await tester.tap(find.byKey(const ValueKey('coluna-nome')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('col_a').last);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('coluna-telefone')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('col_b').last);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('ler-com-colunas')));
      await tester.pumpAndSettle();

      final pedidos = verify(
        () => client.importarContatosDeArquivo(captureAny()),
      ).captured.cast<proto.ImportarContatosDeArquivoRequest>();
      expect(pedidos.last.mapeamento.colunaNome, 0);
      expect(pedidos.last.mapeamento.colunasTelefone, [1]);
      expect(pedidos.last.mapeamento.colunaSobrenome, -1);
      expect(find.byKey(const ValueKey('previa-importacao')), findsOneWidget);
    });

    testWidgets('erro do servidor aparece sem detalhe técnico', (tester) async {
      when(
        () => client.importarContatosDeArquivo(any()),
      ).thenAnswer((_) => falhaGrpc(proto.GrpcError.unavailable('fora do ar')));
      await montarDialogo(
        tester,
        DialogoImportarArquivo(
          controller: controlador(),
          nomeArquivo: 'agenda.vcf',
          conteudo: Uint8List(4),
        ),
      );
      expect(find.byKey(const ValueKey('erro-importacao')), findsOneWidget);
      expect(find.textContaining('fora do ar'), findsNothing);
    });
  });

  group('escolha do arquivo', () {
    Future<void> abrir(
      WidgetTester tester,
      ContatosController controller,
      ArquivoEscolhido? arquivo,
    ) async {
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: Builder(
              builder: (context) => TextButton(
                onPressed: () => abrirImportacaoDeArquivo(
                  context,
                  controller,
                  escolher: () async => arquivo,
                ),
                child: const Text('abrir'),
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('abrir'));
      await tester.pumpAndSettle();
    }

    testWidgets('arquivo acima de 20 MB é recusado no app', (tester) async {
      await abrir(
        tester,
        controlador(),
        ArquivoEscolhido(
          nome: 'grande.csv',
          bytes: Uint8List(tetoDoArquivoEscolhido + 1),
        ),
      );
      expect(find.textContaining('20 MB'), findsOneWidget);
      verifyNever(() => client.importarContatosDeArquivo(any()));
    });

    testWidgets('vCard vai sem as fotos', (tester) async {
      when(() => client.importarContatosDeArquivo(any()))
          .thenAnswer((_) => respostaGrpc(previa()));
      const vcf = 'BEGIN:VCARD\nFN:Ana\nPHOTO:AAAA\n BBBB\nTEL:1\nEND:VCARD\n';
      await abrir(
        tester,
        controlador(),
        ArquivoEscolhido(
          nome: 'agenda.vcf',
          bytes: Uint8List.fromList(utf8.encode(vcf)),
        ),
      );
      final enviado =
          verify(() => client.importarContatosDeArquivo(captureAny()))
                  .captured
                  .single
              as proto.ImportarContatosDeArquivoRequest;
      expect(utf8.decode(enviado.conteudo), isNot(contains('PHOTO')));
    });

    testWidgets('cancelar a escolha não abre nada', (tester) async {
      await abrir(tester, controlador(), null);
      expect(find.byType(AlertDialog), findsNothing);
    });
  });

  group('importações e desfazer', () {
    testWidgets('lista os lotes e desfaz o que pode', (tester) async {
      var desfeito = false;
      when(() => client.listarImportacoesDeContatos(any())).thenAnswer(
        (_) => respostaGrpc(
          proto.ListarImportacoesDeContatosResponse(
            itens: [
              proto.ImportacaoDeContatos(
                id: 2,
                criadoEm: Int64(DateTime(2026, 12, 16).millisecondsSinceEpoch),
                origem: 'agenda_whatsapp',
                gatilho: 'botao',
                criados: 0,
                renomeados: 3,
              ),
              proto.ImportacaoDeContatos(
                id: 1,
                criadoEm: Int64(DateTime(2026, 12, 15).millisecondsSinceEpoch),
                origem: 'arquivo',
                gatilho: 'arquivo',
                criados: 4,
                removiveis: desfeito ? 0 : 4,
                numeros: 2,
                numerosRemoviveis: desfeito ? 0 : 1,
                desfeita: desfeito,
                podeDesfazer: !desfeito,
              ),
            ],
          ),
        ),
      );
      when(() => client.desfazerImportacaoDeContatos(any())).thenAnswer((_) {
        desfeito = true;
        return respostaGrpc(
          proto.DesfazerImportacaoDeContatosResponse(
            removidos: 4,
            numerosRemovidos: 1,
          ),
        );
      });
      await montarDialogo(
        tester,
        DialogoImportacoes(controller: controlador()),
      );

      expect(find.textContaining('só atualizou nomes'), findsOneWidget);
      final soRenomeou = tester.widget<TextButton>(
        find.byKey(const ValueKey('desfazer-2')),
      );
      expect(soRenomeou.onPressed, isNull);

      await tester.tap(find.byKey(const ValueKey('desfazer-1')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('confirmar-desfazer')));
      await tester.pumpAndSettle();

      final pedido =
          verify(() => client.desfazerImportacaoDeContatos(captureAny()))
                  .captured
                  .single
              as proto.DesfazerImportacaoDeContatosRequest;
      expect(pedido.importacaoId, 1);
      expect(
        find.text('4 contatos removidos, números tirados: 1.'),
        findsOneWidget,
      );
    });
  });

  group('página', () {
    void registrar(List<String>? escopos) {
      getIt.registerSingleton<ContatosController>(controlador());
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
      await tester.pumpAndSettle();
    }

    testWidgets('sem operacional:admin não há botões de importação', (
      tester,
    ) async {
      registrar(const ['clientes:read', 'clientes:write']);
      await montar(tester);
      expect(find.byKey(const ValueKey('importar-arquivo')), findsNothing);
      expect(find.byKey(const ValueKey('importacoes')), findsNothing);
    });

    testWidgets('administrador vê importar e importações', (tester) async {
      registrar(const ['operacional:admin', 'clientes:read']);
      await montar(tester);
      expect(find.byKey(const ValueKey('importar-arquivo')), findsOneWidget);
      expect(find.byKey(const ValueKey('importacoes')), findsOneWidget);
    });

    testWidgets('contato importado mostra o selo de origem', (tester) async {
      when(() => client.listMyContatos(any())).thenAnswer(
        (_) => respostaGrpc(
          proto.ListMyContatosResponse(
            contatos: [
              proto.MyContato(id: 9, nomeContato: 'Ana', origem: 'arquivo'),
            ],
          ),
        ),
      );
      registrar(null);
      await montar(tester);
      expect(find.byKey(const ValueKey('selo-origem-9')), findsOneWidget);
    });
  });
}
