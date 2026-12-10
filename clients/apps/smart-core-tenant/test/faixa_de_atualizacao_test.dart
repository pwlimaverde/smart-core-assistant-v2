import 'package:dependencies_module/dependencies_module.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:smart_core_tenant/platform/faixa_de_atualizacao.dart';
import 'package:smart_core_tenant/platform/update_checker.dart';
import 'package:smart_core_tenant/platform/vigia_de_versao.dart';

class _VelopackComVersaoNova implements VelopackGateway {
  int aplicacoes = 0;

  @override
  bool get instalado => true;

  @override
  Future<void> inicializar(String feedUrl) async {}

  @override
  Future<bool> haAtualizacao() async => true;

  @override
  Future<String?> baixarAtualizacao() async => '0.2.4-beta.4';

  @override
  Future<String> versaoInstalada() async => '0.2.4-beta.3';

  @override
  Future<void> atualizarEReiniciar() async => aplicacoes++;
}

void main() {
  late _VelopackComVersaoNova velopack;
  late VigiaDeVersao vigia;

  setUp(() {
    velopack = _VelopackComVersaoNova();
    vigia = VigiaDeVersao(
      checker: UpdateChecker(
        gateway: velopack,
        feedUrl: 'https://releases.smartcoreassistant.com.br/feed/beta',
        suportado: true,
      ),
      consultarVersao: () async => '0.2.4-beta.4',
      versaoLocal: '0.2.4-beta.3',
      naBandeja: () async => false,
    );
  });

  tearDown(() => vigia.dispose());

  Future<void> montar(WidgetTester tester) => tester.pumpWidget(
    MaterialApp(
      theme: AppTheme.light,
      home: Scaffold(body: FaixaDeAtualizacao(vigia: vigia)),
    ),
  );

  testWidgets('sem versão pronta não mostra nada', (tester) async {
    await montar(tester);
    expect(find.text('Reiniciar agora'), findsNothing);
  });

  testWidgets('versão pronta: mostra a versão e os dois botões', (
    tester,
  ) async {
    await montar(tester);
    await tester.runAsync(vigia.tique);
    await tester.pump();

    expect(find.textContaining('0.2.4-beta.4'), findsOneWidget);
    expect(find.text('Reiniciar agora'), findsOneWidget);
    expect(find.text('Depois'), findsOneWidget);
  });

  testWidgets('"Depois" esconde a faixa sem reiniciar', (tester) async {
    await montar(tester);
    await tester.runAsync(vigia.tique);
    await tester.pump();

    await tester.tap(find.text('Depois'));
    await tester.pump();

    expect(find.text('Reiniciar agora'), findsNothing);
    expect(velopack.aplicacoes, 0);
  });

  testWidgets('"Reiniciar agora" aplica a versão', (tester) async {
    await montar(tester);
    await tester.runAsync(vigia.tique);
    await tester.pump();

    await tester.runAsync(() async {
      await tester.tap(find.text('Reiniciar agora'));
      await Future<void>.delayed(const Duration(milliseconds: 10));
    });
    await tester.pump();

    expect(velopack.aplicacoes, 1);
  });
}
