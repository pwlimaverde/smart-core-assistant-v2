import 'dart:async';

/// Conta o que o app está mandando ao servidor agora: chamadas gRPC unárias e
/// envios de arquivo.
///
/// Existe para uma pergunta só: "posso encerrar o processo sem perder nada?".
/// A atualização do app Windows reinicia o processo, e um anexo no meio do
/// envio (ou a renovação do token) se perderia. O texto digitado e enviado não
/// depende disto: ele vai para a fila local em disco antes de sair.
///
/// Streams não contam: ficam abertos o tempo todo e reconectam sozinhos.
class OperacoesEmCurso {
  OperacoesEmCurso();

  /// O contador do app. Quem envia e quem reinicia moram em módulos que não se
  /// conhecem; os testes criam o próprio.
  static final OperacoesEmCurso instancia = OperacoesEmCurso();

  final Set<Object> _abertas = {};
  final List<Completer<void>> _esperas = [];

  bool get livre => _abertas.isEmpty;

  /// Marca o início de uma operação. Chame a função devolvida ao terminar, com
  /// sucesso ou não; chamar de novo não tem efeito.
  void Function() iniciar() {
    final marca = Object();
    _abertas.add(marca);
    return () {
      if (!_abertas.remove(marca) || _abertas.isNotEmpty) return;
      final esperas = List.of(_esperas);
      _esperas.clear();
      for (final espera in esperas) {
        espera.complete();
      }
    };
  }

  /// Conta [acao] do início ao fim, inclusive os intervalos entre as chamadas
  /// que ela faz (autorizar, subir o arquivo, confirmar).
  Future<T> durante<T>(Future<T> Function() acao) async {
    final encerrar = iniciar();
    try {
      return await acao();
    } finally {
      encerrar();
    }
  }

  /// Completa quando não houver nada em curso. Livre desde já: não espera.
  ///
  /// Havendo o que esperar, só vale depois de [quieto] sem nada novo: no envio
  /// de vários anexos o contador zera por um instante entre um e outro.
  Future<void> aguardarLivre({
    Duration quieto = const Duration(seconds: 1),
  }) async {
    while (!livre) {
      final espera = Completer<void>();
      _esperas.add(espera);
      await espera.future;
      await Future<void>.delayed(quieto);
    }
  }
}
