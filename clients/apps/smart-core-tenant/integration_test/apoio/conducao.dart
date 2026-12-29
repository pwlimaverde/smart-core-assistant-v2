import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';

/// Tela, rede e disco são reais: a espera é por condição, com teto folgado para
/// o runner, e nunca `pumpAndSettle` (o stream e os indicadores não assentam).
Future<void> esperarAte(
  WidgetTester tester,
  bool Function() pronto, {
  required String oQue,
  Duration teto = const Duration(seconds: 30),
}) async {
  final relogio = Stopwatch()..start();
  while (!pronto()) {
    if (relogio.elapsed > teto) fail('não apareceu em $teto: $oQue');
    await tester.pump(const Duration(milliseconds: 100));
  }
}

Future<void> esperar(WidgetTester tester, Finder alvo) => esperarAte(
  tester,
  () => alvo.evaluate().isNotEmpty,
  oQue: alvo.toString(),
);

/// Deixa a animação em curso (menu, diálogo, transição) terminar.
Future<void> assentar(WidgetTester tester) async {
  for (var i = 0; i < 6; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

Future<void> tocar(
  WidgetTester tester,
  Finder alvo, {
  int botao = 1, // kPrimaryButton
}) async {
  await esperar(tester, alvo);
  await tester.ensureVisible(alvo);
  await assentar(tester);
  await tester.tap(alvo, buttons: botao);
  await assentar(tester);
}

/// O campo de texto pelo rótulo ou, sem rótulo, pela dica.
Finder campo(String rotulo) => find.byWidgetPredicate(
  (w) =>
      w is TextField &&
      (w.decoration?.labelText == rotulo || w.decoration?.hintText == rotulo),
  description: 'campo "$rotulo"',
);

Future<void> escrever(WidgetTester tester, Finder alvo, String texto) async {
  await esperar(tester, alvo);
  final foco = tester
      .state<EditableTextState>(
        find.descendant(of: alvo, matching: find.byType(EditableText)),
      )
      .widget
      .focusNode;
  // Como uma pessoa: clica e só digita com o cursor no campo. Sem o foco, o
  // `enterText` perde o texto em silêncio.
  if (!foco.hasPrimaryFocus) {
    await tocar(tester, alvo);
    await esperarAte(
      tester,
      () => foco.hasPrimaryFocus,
      oQue: 'o foco no $alvo',
    );
  }
  await tester.enterText(alvo, texto);
  await tester.pump(const Duration(milliseconds: 100));
}

String textoDo(WidgetTester tester, Finder alvo) =>
    tester.widget<TextField>(alvo).controller!.text;

/// Grava a janela inteira em PNG. O `takeScreenshot` do integration_test não
/// existe no Windows; a camada da raiz da árvore dá a mesma imagem.
Future<void> imprimir(WidgetTester tester, String nome) async {
  await assentar(tester);
  final raiz = tester.binding.renderViews.first;
  final imagem = await (raiz.debugLayer! as OffsetLayer).toImage(
    raiz.paintBounds,
  );
  final bytes = await imagem.toByteData(format: ui.ImageByteFormat.png);
  imagem.dispose();
  final pasta = Directory(
    Platform.environment['PRINTS_DIR'] ??
        '${Directory.systemTemp.path}${Platform.pathSeparator}prints-tenant',
  )..createSync(recursive: true);
  File('${pasta.path}${Platform.pathSeparator}$nome.png').writeAsBytesSync(
    bytes!.buffer.asUint8List(),
  );
}

/// Uma foto de perfil inventada, em PNG.
Future<List<int>> desenharFoto() async {
  final gravador = ui.PictureRecorder();
  Canvas(gravador)
    ..drawColor(const Color(0xFF2E7D32), BlendMode.src)
    ..drawCircle(const Offset(48, 38), 18, Paint()..color = Colors.white)
    ..drawCircle(const Offset(48, 96), 34, Paint()..color = Colors.white);
  final imagem = await gravador.endRecording().toImage(96, 96);
  final bytes = await imagem.toByteData(format: ui.ImageByteFormat.png);
  return bytes!.buffer.asUint8List();
}
