import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart' show kSecondaryMouseButton;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

/// Plano 46 — o corretor do próprio Windows (pt-BR) no campo da conversa.
///
/// O Flutter só traz corretor nativo em Android e iOS. Aqui o runner responde
/// pelo canal `smartcore/ortografia`: nada sai do computador. Sem o dicionário
/// pt-BR instalado a resposta é nula, e o campo funciona como antes.
final class OrtografiaDoWindows implements SpellCheckService {
  static const _canal = MethodChannel('smartcore/ortografia');

  @override
  Future<List<SuggestionSpan>?> fetchSpellCheckSuggestions(
    Locale locale,
    String text,
  ) async {
    final List<Object?>? erros;
    try {
      erros = await _canal.invokeListMethod<Object?>('verificar', text);
    } on MissingPluginException {
      return null;
    } on PlatformException {
      return null;
    }
    if (erros == null) return null;
    return [
      for (final erro in erros)
        if (erro case [final int inicio, final int fim, ...final correcoes])
          if (inicio >= 0 && inicio < fim && fim <= text.length)
            SuggestionSpan(
              TextRange(start: inicio, end: fim),
              correcoes.whereType<String>().toList(),
            ),
    ];
  }
}

/// O sublinhado e as correções do botão direito num campo de texto.
final class OrtografiaDoCampo {
  OrtografiaDoCampo._();

  /// Nulo fora do app Windows: lá o campo não muda.
  static OrtografiaDoCampo? criar() =>
      !kIsWeb && defaultTargetPlatform == TargetPlatform.windows
      ? OrtografiaDoCampo._()
      : null;

  /// O tamanho do menu: mais que isso vira uma lista difícil de ler.
  static const maximoDeCorrecoes = 5;

  final configuracao = SpellCheckConfiguration(
    spellCheckService: OrtografiaDoWindows(),
  );

  /// Onde o botão direito foi apertado. No desktop esse clique não move o
  /// cursor, então a palavra vem do ponto clicado.
  Offset? _clique;

  void aoApertar(PointerDownEvent evento) => _clique =
      evento.buttons == kSecondaryMouseButton ? evento.position : null;

  /// As correções da palavra errada sob o clique (ou sob o cursor, quando o
  /// menu abre pelo teclado).
  List<ContextMenuButtonItem> itensDoMenu(EditableTextState campo) {
    final clique = _clique;
    final posicao = clique == null
        ? campo.textEditingValue.selection.extentOffset
        : campo.renderEditable.getPositionForPoint(clique).offset;
    // A verificação chega depois da tecla: trecho de um texto anterior trocaria
    // a palavra errada.
    if (campo.spellCheckResults?.spellCheckedText !=
        campo.textEditingValue.text) {
      return const [];
    }
    final erro = campo.findSuggestionSpanAtCursorIndex(posicao);
    if (erro == null) return const [];
    return [
      for (final correcao in erro.suggestions.take(maximoDeCorrecoes))
        ContextMenuButtonItem(
          label: correcao,
          onPressed: () {
            campo
              ..hideToolbar()
              ..userUpdateTextEditingValue(
                campo.textEditingValue.replaced(erro.range, correcao),
                SelectionChangedCause.toolbar,
              );
          },
        ),
    ];
  }
}
