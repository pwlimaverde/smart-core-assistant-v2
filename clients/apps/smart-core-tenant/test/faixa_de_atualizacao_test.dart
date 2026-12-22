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
  late OperacoesEmCurso operacoes;
  late VigiaDeVersao vigia;

  setUp(() {
    velopack = _VelopackComVersaoNova();
    operacoes = OperacoesEmCurso();
    vigia = VigiaDeVersao(
      checker: UpdateChecker(
        gateway: velopack,
        feedUrl: 'https://releases.smartcoreassistant.com.br/feed/beta',
        suportado: true,
      ),
      consultarVersao: () async => '0.2.4-beta.4',
      versaoLocal: '0.2.4-beta.3',
      operacoes: operacoes,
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
    expect(find.text('Atualizar agora'), findsNothing);
  });

  testWidgets('versão pronta: mostra a versão e os dois botões', (
    tester,
  ) async {
    await montar(tester);
    await tester.runAsync(vigia.tique);
    await tester.pump();

    expect(find.textContaining('0.2.4-beta.4'), findsOneWidget);
    expect(find.text('Atualizar agora'), findsOneWidget);
    expect(find.text('Depois'), findsOneWidget);
  });

  testWidgets('"Depois" deixa o botão fixo e o aviso volta em uma hora', (
    tester,
  ) async {
    await montar(tester);
    await tester.runAsync(vigia.tique);
    await tester.pump();

    await tester.tap(find.text('Depois'));
    await tester.pump();
    expect(find.text('Atualizar agora'), findsNothing);
    expect(find.text('Atualização disponível'), findsOneWidget);

    await tester.pump(const Duration(minutes: 59));
    expect(find.text('Atualizar agora'), findsNothing);

    await tester.pump(const Duration(minutes: 1));
    await tester.pump();
    expect(find.text('Atualizar agora'), findsOneWidget);
    expect(find.text('Atualização disponível'), findsNothing);
    expect(velopack.aplicacoes, 0);
  });

  testWidgets('o botão fixo dispara a atualização', (tester) async {
    await montar(tester);
    await tester.runAsync(vigia.tique);
    await tester.pump();
    await tester.tap(find.text('Depois'));
    await tester.pump();

    await tester.runAsync(() async {
      await tester.tap(find.text('Atualização disponível'));
      await Future<void>.delayed(const Duration(milliseconds: 10));
    });
    await tester.pump();

    expect(velopack.aplicacoes, 1);
  });

  testWidgets('com envio em curso, avisa que está esperando', (tester) async {
    await montar(tester);
    await tester.runAsync(vigia.tique);
    await tester.pump();

    operacoes.iniciar();
    await tester.tap(find.text('Atualizar agora'));
    await tester.pump();

    expect(find.text('Aguardando um envio terminar'), findsOneWidget);
    expect(find.text('Atualizar agora'), findsNothing);
    expect(find.text('Depois'), findsOneWidget);
    expect(velopack.aplicacoes, 0);
  });

  testWidgets('"Atualizar agora" aplica a versão', (tester) async {
    await montar(tester);
    await tester.runAsync(vigia.tique);
    await tester.pump();

    await tester.runAsync(() async {
      await tester.tap(find.text('Atualizar agora'));
      await Future<void>.delayed(const Duration(milliseconds: 10));
    });
    await tester.pump();

    expect(velopack.aplicacoes, 1);
  });
}
