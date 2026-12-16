import 'dart:typed_data';

/// D2 (plano 44, D-D8) — tira as propriedades `PHOTO`, `LOGO` e `SOUND` de um
/// vCard, com as linhas de continuação, antes de enviar ao servidor.
///
/// A exportação do Android e do iPhone embute a foto em base64 e passa fácil
/// dos 3 MB que o servidor aceita. Remover a foto não é interpretar o contato:
/// o servidor lê o resto e ignora essas propriedades de qualquer forma.
///
/// Trabalha nos bytes (qualquer codificação compatível com ASCII nas quebras
/// de linha): uma linha que começa com `PHOTO`, `LOGO` ou `SOUND` (com ou sem
/// grupo, `item1.PHOTO`) seguida de `;` ou `:` sai, junto com as linhas
/// dobradas seguintes (começam com espaço ou tab) e a linha vazia que a
/// versão 2.1 deixa depois do base64.
Uint8List removerFotosDoVcard(Uint8List vcard) {
  final saida = BytesBuilder(copy: false);
  final linhas = _linhas(vcard);
  var pulando = false;
  for (final linha in linhas) {
    final dobrada =
        linha.isNotEmpty && (linha.first == 0x20 || linha.first == 0x09);
    if (pulando) {
      if (dobrada) continue;
      pulando = false;
      // A 2.1 fecha o base64 com uma linha vazia.
      if (_vazia(linha)) continue;
    }
    if (!dobrada && _ehMidia(linha)) {
      pulando = true;
      continue;
    }
    saida.add(linha);
  }
  return saida.takeBytes();
}

/// As linhas, cada uma com o seu `\n` (o último pedaço pode não ter).
List<Uint8List> _linhas(Uint8List bytes) {
  final linhas = <Uint8List>[];
  var inicio = 0;
  for (var i = 0; i < bytes.length; i++) {
    if (bytes[i] == 0x0A) {
      linhas.add(Uint8List.sublistView(bytes, inicio, i + 1));
      inicio = i + 1;
    }
  }
  if (inicio < bytes.length) {
    linhas.add(Uint8List.sublistView(bytes, inicio));
  }
  return linhas;
}

bool _vazia(Uint8List linha) =>
    linha.every((b) => b == 0x0A || b == 0x0D || b == 0x20 || b == 0x09);

const _midias = ['PHOTO', 'LOGO', 'SOUND'];

bool _ehMidia(Uint8List linha) {
  // Só o começo interessa: nome (com grupo opcional) até `;` ou `:`.
  final cabeca = String.fromCharCodes(
    linha.take(48).takeWhile((b) => b != 0x3A && b != 0x3B && b != 0x0A),
  ).toUpperCase();
  final semGrupo = cabeca.contains('.')
      ? cabeca.substring(cabeca.lastIndexOf('.') + 1)
      : cabeca;
  return _midias.contains(semGrupo.trim());
}
