import 'dart:async';

import 'package:core_module/core_module.dart' show LocalStorageService;
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/sugestao_escrita.dart';
import 'package:operacional_module/src/features/atendimento/domain/streams/atendimento_evento_stream.dart';
import 'package:operacional_module/src/features/atendimento/domain/usecases/atendimento_usecases.dart';
import 'package:operacional_module/src/features/atendimento/presentation/pages/chat_page.dart';

import '../../support/fake_gateway.dart';

const _texto = 'os adesivo fica pronto amanha';
const _sugestao = 'Os adesivos ficam prontos amanhã.';

final class _Guarda implements LocalStorageService {
  final Map<String, String> valores;

  _Guarda(this.valores);

  @override
  Future<void> init() async {}
  @override
  String? read(String key) => valores[key];
  @override
  Future<void> write(String key, String value) async => valores[key] = value;
  @override
  Future<void> delete(String key) async => valores.remove(key);
}

/// Plano 46 — a sugestão de escrita no compositor da conversa.
void main() {
  final getIt = GetIt.instance;
  late FakeAtendimentoGateway gateway;
  late _Guarda guarda;

  setUp(() {
    guarda = _Guarda({chaveAvisoDeSugestao: '1'});
    gateway =
        FakeAtendimentoGateway(
            thread: [mensagemDeTeste(id: 1, timestamp: DateTime(2026, 8, 1))],
          )
          ..aoSugerir = (_) async =>
              const SugestaoDeEscrita(SituacaoDaSugestao.sugerida, _sugestao);
  });

  tearDown(() => getIt.reset());

  Future<void> montar(WidgetTester tester, {double largura = 1400}) async {
    tester.view.physicalSize = Size(largura, 1200);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    final u = usecasesSobre(gateway);
    getIt
      ..registerSingleton<LocalStorageService>(guarda)
      ..registerSingleton<GetThreadUsecase>(u.thread)
      ..registerSingleton<SendOutboundMessageUsecase>(u.send)
      ..registerSingleton<AtendimentoEventoStream>(u.eventos)
      ..registerSingleton<GetFichaUsecase>(u.ficha)
      ..registerSingleton<CriarEtiquetaUsecase>(u.criarEtiqueta)
      ..registerSingleton<AlternarEtiquetaUsecase>(u.alternarEtiqueta)
      ..registerSingleton<CriarNotaUsecase>(u.criarNota)
      ..registerSingleton<DefinirBotDaConversaUsecase>(u.definirBot)
      ..registerSingleton<DefinirValorCampoUsecase>(u.definirValorCampo)
      ..registerSingleton<EnviarPresencaUsecase>(u.presenca)
      ..registerSingleton<ObterSugestaoEscritaUsecase>(u.obterSugestao)
      ..registerSingleton<DefinirSugestaoEscritaUsecase>(u.definirSugestao)
      ..registerSingleton<SugerirEscritaUsecase>(u.sugerirEscrita);
    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(body: PainelDeConversa(atendimentoId: 7)),
      ),
    );
    await tester.pumpAndSettle();
  }

  Future<void> desmontar(WidgetTester tester) async {
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump();
  }

  TextEditingController campo(WidgetTester tester) =>
      tester.widget<TextField>(find.byType(TextField)).controller!;

  Future<void> digitarEPausar(
    WidgetTester tester, [
    String texto = _texto,
  ]) async {
    await tester.enterText(find.byType(TextField), texto);
    await tester.pump(const Duration(seconds: 1));
    await tester.pump();
  }

  testWidgets('mostra, usa, desfaz e mantém o foco no campo', (tester) async {
    await montar(tester);
    await digitarEPausar(tester);
    expect(find.text(_sugestao), findsOneWidget);
    expect(campo(tester).text, _texto);

    await tester.tap(find.text('Usar sugestão'));
    await tester.pump();
    expect(campo(tester).text, _sugestao);
    expect(find.text('Usar sugestão'), findsNothing);
    expect(
      tester.widget<EditableText>(find.byType(EditableText)).focusNode.hasFocus,
      isTrue,
    );

    await tester.tap(find.text('Desfazer'));
    await tester.pump();
    expect(campo(tester).text, _texto);
    expect(gateway.textosParaSugerir, [_texto]);
    expect(gateway.presencasEnviadas, isNotEmpty);
    await desmontar(tester);
  });

  testWidgets('Ctrl+Espaço usa a sugestão; dispensar a esconde', (
    tester,
  ) async {
    await montar(tester);
    await digitarEPausar(tester);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyEvent(LogicalKeyboardKey.space);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    await tester.pump();
    expect(campo(tester).text, _sugestao);

    await digitarEPausar(tester, '$_texto cedo');
    await tester.tap(find.byTooltip('Dispensar'));
    await tester.pump();
    expect(find.text('Usar sugestão'), findsNothing);
    expect(campo(tester).text, '$_texto cedo');
    await desmontar(tester);
  });

  testWidgets('enviar durante o pedido manda o texto digitado, uma vez', (
    tester,
  ) async {
    final resposta = Completer<SugestaoDeEscrita>();
    gateway.aoSugerir = (_) => resposta.future;
    await montar(tester);
    await digitarEPausar(tester);
    expect(gateway.textosParaSugerir, hasLength(1));

    await tester.tap(find.byTooltip('Enviar mensagem'));
    await tester.pump();
    expect(gateway.chamadasSend, 1);
    expect(campo(tester).text, isEmpty);

    resposta.complete(
      const SugestaoDeEscrita(SituacaoDaSugestao.sugerida, _sugestao),
    );
    await tester.pump();
    expect(find.text('Usar sugestão'), findsNothing);
    expect(campo(tester).text, isEmpty);
    await desmontar(tester);
  });

  testWidgets('erro da IA não mostra aviso nenhum', (tester) async {
    gateway.aoSugerir = (_) async => throw StateError('rede');
    await montar(tester);
    await digitarEPausar(tester);
    expect(gateway.textosParaSugerir, hasLength(1));
    expect(find.byType(SnackBar), findsNothing);
    expect(find.text('Usar sugestão'), findsNothing);
    await desmontar(tester);
  });

  testWidgets('nota interna não pede e não mostra o controle', (tester) async {
    await montar(tester);
    expect(find.text('Sugestões'), findsOneWidget);
    await tester.tap(find.text('Nota interna'));
    await tester.pump();
    await digitarEPausar(tester);
    expect(find.text('Sugestões'), findsNothing);
    expect(gateway.textosParaSugerir, isEmpty);
    await desmontar(tester);
  });

  testWidgets('servidor antigo: conversa igual, sem o controle', (
    tester,
  ) async {
    gateway.erroPreferenciaDeSugestao = StateError('UNIMPLEMENTED');
    await montar(tester);
    await digitarEPausar(tester);
    expect(find.text('Sugestões'), findsNothing);
    expect(gateway.textosParaSugerir, isEmpty);
    await desmontar(tester);
  });

  testWidgets('o menu desliga nesta conversa e liga em todas', (tester) async {
    await montar(tester);
    await tester.tap(find.text('Sugestões'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Nesta conversa'));
    await tester.pumpAndSettle();
    await digitarEPausar(tester);
    expect(gateway.textosParaSugerir, isEmpty);

    await tester.tap(find.text('Sugestões'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Ligar em todas as minhas conversas'));
    await tester.pumpAndSettle();
    expect(gateway.preferenciasDefinidas, [(7, false), (null, true)]);

    // Já vale para todas: só resta a escolha contrária.
    await tester.tap(find.text('Sugestões'));
    await tester.pumpAndSettle();
    expect(find.text('Ligar em todas as minhas conversas'), findsNothing);
    gateway.erroPreferenciaDeSugestao = StateError('rede');
    await tester.tap(find.text('Desligar em todas as minhas conversas'));
    await tester.pumpAndSettle();
    expect(find.byType(SnackBar), findsOneWidget);
    await desmontar(tester);
  });

  testWidgets('primeiro uso avisa antes de mandar o texto', (tester) async {
    guarda.valores.clear();
    await montar(tester);
    await digitarEPausar(tester);
    expect(find.textContaining('serviço de IA da empresa'), findsOneWidget);
    expect(gateway.textosParaSugerir, isEmpty);

    await tester.tap(find.text('Entendi'));
    await tester.pump();
    await tester.pump();
    expect(gateway.textosParaSugerir, [_texto]);
    expect(guarda.valores[chaveAvisoDeSugestao], '1');
    await desmontar(tester);
  });

  testWidgets('desligar pelo aviso vale para todas e nada é enviado', (
    tester,
  ) async {
    guarda.valores.clear();
    await montar(tester);
    await digitarEPausar(tester);
    await tester.tap(find.text('Desligar sugestões'));
    await tester.pumpAndSettle();
    expect(gateway.preferenciasDefinidas, [(null, false)]);
    expect(gateway.textosParaSugerir, isEmpty);
    expect(find.text('Entendi'), findsNothing);
    await desmontar(tester);
  });

  testWidgets('correção automática vale para nota e pode ser desligada', (
    tester,
  ) async {
    await montar(tester);
    await tester.tap(find.text('Nota interna'));
    await tester.pump();

    Future<void> digitarNao() async {
      await tester.enterText(find.byType(TextField), 'Eu nao');
      await tester.enterText(find.byType(TextField), 'Eu nao ');
      await tester.pump();
    }

    await digitarNao();
    expect(campo(tester).text, 'Eu não ');

    await tester.tap(find.text('Correção'));
    await tester.pumpAndSettle();
    expect(find.text('Nesta conversa'), findsNothing);
    await tester.tap(find.text('Correção automática'));
    await tester.pumpAndSettle();
    expect(guarda.valores[chaveCorrecaoAutomatica], '0');
    await digitarNao();
    expect(campo(tester).text, 'Eu nao ');
    expect(gateway.textosParaSugerir, isEmpty);
    await desmontar(tester);
  });

  testWidgets('em janela estreita o controle desce, sem estourar a linha', (
    tester,
  ) async {
    // Metade da janela de 700, com a ficha aberta ao lado.
    await montar(tester, largura: 350);
    expect(tester.takeException(), isNull);
    expect(
      tester.getTopLeft(find.text('Sugestões')).dy,
      greaterThan(tester.getBottomLeft(find.text('Mensagem')).dy),
    );
    await desmontar(tester);
  });
}
