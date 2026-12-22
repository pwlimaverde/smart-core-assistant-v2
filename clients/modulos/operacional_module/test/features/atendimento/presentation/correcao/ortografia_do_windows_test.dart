import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:operacional_module/src/features/atendimento/presentation/correcao/ortografia_do_windows.dart';

const _canal = MethodChannel('smartcore/ortografia');

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  final mensageiro =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;

  void responder(Object? Function(String texto) resposta) =>
      mensageiro.setMockMethodCallHandler(
        _canal,
        (chamada) async => resposta(chamada.arguments as String),
      );

  tearDown(() => mensageiro.setMockMethodCallHandler(_canal, null));

  Future<List<SuggestionSpan>?> verificar(String texto) =>
      OrtografiaDoWindows().fetchSpellCheckSuggestions(
        const Locale('pt', 'BR'),
        texto,
      );

  test('converte os erros e ignora trecho fora do texto', () async {
    responder(
      (_) => [
        [0, 7, 'adesivo', 'adesivos'],
        [8, 99, 'fora'],
        [3, 3],
        'lixo',
      ],
    );
    final erros = await verificar('adezivo ok');
    expect(erros, hasLength(1));
    expect(erros!.single.range, const TextRange(start: 0, end: 7));
    expect(erros.single.suggestions, ['adesivo', 'adesivos']);
  });

  test('sem dicionário, sem canal ou com falha: nada muda', () async {
    responder((_) => null);
    expect(await verificar('adezivo'), isNull);
    responder((_) => throw PlatformException(code: 'x'));
    expect(await verificar('adezivo'), isNull);
    mensageiro.setMockMethodCallHandler(_canal, null);
    expect(await verificar('adezivo'), isNull);
  });

  test('fora do Windows o campo não muda', () {
    debugDefaultTargetPlatformOverride = TargetPlatform.android;
    addTearDown(() => debugDefaultTargetPlatformOverride = null);
    expect(OrtografiaDoCampo.criar(), isNull);
  });

  testWidgets(
    'o botão direito corrige a palavra clicada, não a do cursor',
    (tester) async {
      responder(
        (texto) => texto.contains('adezivo')
            ? [
                [3, 10, 'adesivo', 'b', 'c', 'd', 'e', 'f'],
              ]
            : <Object?>[],
      );
      final ortografia = OrtografiaDoCampo.criar()!;
      final controller = TextEditingController();
      addTearDown(controller.dispose);
      var mudancas = 0;
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: Listener(
              onPointerDown: ortografia.aoApertar,
              child: TextField(
                controller: controller,
                spellCheckConfiguration: ortografia.configuracao,
                onChanged: (_) => mudancas++,
                contextMenuBuilder: (_, campo) =>
                    AdaptiveTextSelectionToolbar.buttonItems(
                      anchors: campo.contextMenuAnchors,
                      buttonItems: ortografia.itensDoMenu(campo),
                    ),
              ),
            ),
          ),
        ),
      );
      // O emoji ocupa duas posições: os índices são os do Dart (UTF-16).
      await tester.enterText(find.byType(TextField), '😀 adezivo ok');
      await tester.pumpAndSettle();

      final campo = tester.state<EditableTextState>(find.byType(EditableText));
      Future<void> clicarEm(int indice) async {
        final render = campo.renderEditable;
        final ponto = render.localToGlobal(
          render.getLocalRectForCaret(TextPosition(offset: indice)).center,
        );
        await tester.tapAt(
          ponto,
          buttons: kSecondaryMouseButton,
          kind: PointerDeviceKind.mouse,
        );
        await tester.pumpAndSettle();
      }

      await clicarEm(6);
      expect(find.text('adesivo'), findsOneWidget);
      expect(find.text('e'), findsOneWidget);
      expect(find.text('f'), findsNothing, reason: 'até cinco correções');

      mudancas = 0;
      await tester.tap(find.text('adesivo'));
      await tester.pumpAndSettle();
      expect(controller.text, '😀 adesivo ok');
      expect(mudancas, 1, reason: 'conta como digitação');

      // Verificação que não voltou: os trechos são do texto anterior.
      await tester.enterText(find.byType(TextField), '😀 adezivo ok');
      await tester.pumpAndSettle();
      responder((_) => null);
      await tester.enterText(find.byType(TextField), 'ok 😀 adezivo');
      await tester.pumpAndSettle();
      await clicarEm(7);
      expect(find.text('adesivo'), findsNothing);
    },
    variant: const TargetPlatformVariant({TargetPlatform.windows}),
  );
}
