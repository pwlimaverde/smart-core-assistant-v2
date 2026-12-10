import 'package:api_client/api_client.dart' as proto;
import 'package:api_client/testing.dart';
import 'package:dependencies_module/dependencies_module.dart';
import 'package:fixnum/fixnum.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:mocktail/mocktail.dart';
import 'package:tenant_module/src/features/versao/data/versao_datasource.dart';
import 'package:tenant_module/src/features/versao/domain/versao_do_app.dart';
import 'package:tenant_module/src/features/versao/presentation/aviso_versao.dart';
import 'package:tenant_module/src/shared/consultar_versao_publicada.dart';

class _MockAdminClient extends Mock implements proto.AdminServiceClient {}

/// P11 — aviso de versão nova do app Windows.
void main() {
  late _MockAdminClient client;

  setUpAll(() => registerFallbackValue(proto.GetVersaoDoAppRequest()));
  setUp(() => client = _MockAdminClient());
  tearDown(() => GetIt.instance.reset());

  void publicado(int build, {String url = 'https://x/app.zip'}) {
    when(() => client.getVersaoDoApp(any())).thenAnswer(
      (_) => respostaGrpc(
        proto.GetVersaoDoAppResponse(
          buildAtual: Int64(build),
          urlDownload: url,
          notas: 'correções no chat',
        ),
      ),
    );
    GetIt.instance.registerSingleton<ConsultarVersaoUsecase>(
      ConsultarVersaoUsecase(
        repository: ConsultarVersaoRepository(
          datasource: ConsultarVersaoDatasource(client: client),
        ),
      ),
    );
  }

  group('quando avisar', () {
    const v = VersaoPublicada(build: 202609191200, urlDownload: 'u', notas: '');

    test('só com build publicado maior que o local', () {
      expect(v.maisNovaQue(202609181200), isTrue);
      expect(v.maisNovaQue(202609191200), isFalse);
      expect(v.maisNovaQue(202609201200), isFalse);
    });

    test('build local desconhecido nunca avisa', () {
      // Sem saber a própria versão, o app não tem como dizer que está velho.
      expect(v.maisNovaQue(0), isFalse);
    });

    test('sem link para baixar não avisa', () {
      // Faixa sem botão seria só incômodo.
      const semUrl = VersaoPublicada(build: 9, urlDownload: '', notas: '');
      expect(semUrl.maisNovaQue(1), isFalse);
    });
  });

  testWidgets('versão nova aparece com o botão de baixar', (tester) async {
    publicado(202609191200);

    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(
          body: AvisoVersao(build: 202609010000, somenteDesktop: false),
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.textContaining('versão nova'), findsOneWidget);
    expect(find.text('Baixar'), findsOneWidget);

    await tester.tap(find.text('Depois'));
    await tester.pump();
    expect(find.text('Baixar'), findsNothing);
  });

  testWidgets('na mesma versão não aparece nada', (tester) async {
    publicado(202609010000);

    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(
          body: AvisoVersao(build: 202609010000, somenteDesktop: false),
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('Baixar'), findsNothing);
  });
  testWidgets(
    'build do Velopack (versão carimbada) não mostra a faixa do zip',
    (tester) async {
      publicado(202609191200);

      await tester.pumpWidget(
        const MaterialApp(
          home: Scaffold(
            body: AvisoVersao(
              build: 202609010000,
              somenteDesktop: false,
              versao: '0.2.4-beta.3',
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Baixar'), findsNothing);
    },
  );

  group('versão publicada no canal (app aberto)', () {
    void registrar() =>
        GetIt.instance.registerSingleton<ConsultarVersaoUsecase>(
          ConsultarVersaoUsecase(
            repository: ConsultarVersaoRepository(
              datasource: ConsultarVersaoDatasource(client: client),
            ),
          ),
        );

    test('envia o canal e devolve a versão publicada', () async {
      when(() => client.getVersaoDoApp(any())).thenAnswer(
        (_) => respostaGrpc(
          proto.GetVersaoDoAppResponse(
            versao: ' 0.2.4-beta.4 ',
            publicadaEmMs: Int64(1796860617000),
          ),
        ),
      );
      registrar();

      expect(await consultarVersaoPublicada('beta'), '0.2.4-beta.4');
      final pedido =
          verify(() => client.getVersaoDoApp(captureAny())).captured.single
              as proto.GetVersaoDoAppRequest;
      expect(pedido.canal, 'beta');
      expect(pedido.plataforma, 'windows');
    });

    test(
      'servidor sem o campo (resposta vazia) vira null, não "em dia"',
      () async {
        when(
          () => client.getVersaoDoApp(any()),
        ).thenAnswer((_) => respostaGrpc(proto.GetVersaoDoAppResponse()));
        registrar();

        expect(await consultarVersaoPublicada('beta'), isNull);
      },
    );

    test('falha do RPC vira null', () async {
      when(
        () => client.getVersaoDoApp(any()),
      ).thenThrow(Exception('sem sessão'));
      registrar();

      expect(await consultarVersaoPublicada('beta'), isNull);
    });

    test('sem o módulo registrado devolve null', () async {
      expect(await consultarVersaoPublicada('beta'), isNull);
    });
  });
}
