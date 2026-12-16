import 'package:flutter/foundation.dart' show listEquals;

/// V3 (primeira fatia) — CPF e CNPJ que o cliente escreveu na conversa.
///
/// Só entra documento com dígito verificador válido. A sugestão de vínculo
/// exige, além disso, que o documento bata com um cliente já cadastrado, e
/// quem confirma é o atendente. Nenhum documento vai para log.
abstract final class DocumentosDaConversa {
  static bool cpfValido(String cpf) {
    if (cpf.length != 11 || !_somenteDigitos(cpf) || _todosIguais(cpf)) {
      return false;
    }
    final d = _digitos(cpf);
    int dv(int n) {
      var soma = 0;
      for (var i = 0; i < n; i++) {
        soma += d[i] * (n + 1 - i);
      }
      final resto = soma * 10 % 11;
      return resto == 10 ? 0 : resto;
    }

    return dv(9) == d[9] && dv(10) == d[10];
  }

  /// CNPJ numérico ou alfanumérico (plano 44, C0): desde 2026 a Receita
  /// emite CNPJ com letras nas 12 primeiras posições. O valor de cada
  /// caractere é o código ASCII − 48 (`0` vale 0, `A` vale 17); para CNPJ só
  /// com dígitos o cálculo é o antigo. Recebe o CNPJ sem máscara, em
  /// maiúsculas.
  static bool cnpjValido(String cnpj) {
    if (!_formatoDeCnpj.hasMatch(cnpj) || _todosIguais(cnpj)) {
      return false;
    }
    final d = [for (final c in cnpj.codeUnits) c - 48];
    int dv(int n) {
      var soma = 0;
      var peso = 2;
      for (var i = n - 1; i >= 0; i--) {
        soma += d[i] * peso;
        peso = peso == 9 ? 2 : peso + 1;
      }
      final resto = soma % 11;
      return resto < 2 ? 0 : 11 - resto;
    }

    return dv(12) == d[12] && dv(13) == d[13];
  }

  static final RegExp _formatoDeCnpj = RegExp(r'^[0-9A-Z]{12}\d{2}$');

  /// CNPJ alfanumérico no texto (plano 44, C0): os blocos 2-3-3-4-2 de
  /// letras e dígitos, com a máscara ou um espaço opcional entre eles, sem
  /// letra ou dígito colado antes ou depois. Só vale se tiver ao menos uma
  /// letra (o numérico segue [_candidato]) e o DV conferir.
  static final RegExp _candidatoAlfanumerico = RegExp(
    r'(?<![\w.\-/])'
    r'[0-9A-Za-z]{2}[ .\-/]?[0-9A-Za-z]{3}[ .\-/]?[0-9A-Za-z]{3}'
    r'[ .\-/]?[0-9A-Za-z]{4}[ .\-/]?\d{2}'
    r'(?![\w]|[.\-/]\w)',
  );

  /// Onde pode haver um documento no texto. Duas formas, a mesma regra do
  /// servidor (`digitos_delimitados`):
  ///
  /// 1. os blocos da máscara oficial — CPF 3-3-3-2, CNPJ 2-3-3-4-2 — com um
  ///    espaço ou um caractere de máscara entre eles (`529 982 247 25`), sem
  ///    outro número colado antes ou depois;
  /// 2. dígitos e máscara sem espaço (`529.982.247-25`, `52998224725`).
  ///
  /// Espaço fora do desenho dos blocos separa números diferentes: telefone
  /// (`11 99999-8888`) e dois números seguidos não viram documento.
  static final RegExp _candidato = RegExp(
    r'(?<![\d.\-/])(?<!\d )'
    r'(?:\d{3}[ .\-/]\d{3}[ .\-/]\d{3}[ .\-/]\d{2}'
    r'|\d{2}[ .\-/]\d{3}[ .\-/]\d{3}[ .\-/]\d{4}[ .\-/]\d{2})'
    r'(?![.\-/]?\d)(?! \d)'
    r'|\d[\d.\-/]*\d',
  );

  /// Documentos válidos achados nos textos, sem repetição e na ordem em que
  /// aparecem. Aceita pontuação (`529.982.247-25`), só dígitos, ou os blocos
  /// separados por um espaço (`529 982 247 25`).
  static List<String> extrair(Iterable<String> textos) {
    final achados = <String>[];
    for (final texto in textos) {
      for (final m in _candidato.allMatches(texto)) {
        final digitos = m.group(0)!.replaceAll(RegExp(r'\D'), '');
        final valido =
            (digitos.length == 11 && cpfValido(digitos)) ||
            (digitos.length == 14 && cnpjValido(digitos));
        if (valido && !achados.contains(digitos)) achados.add(digitos);
      }
      for (final m in _candidatoAlfanumerico.allMatches(texto)) {
        final cnpj = m
            .group(0)!
            .toUpperCase()
            .replaceAll(RegExp(r'[^0-9A-Z]'), '');
        final temLetra = cnpj.contains(RegExp(r'[A-Z]'));
        if (temLetra && cnpjValido(cnpj) && !achados.contains(cnpj)) {
          achados.add(cnpj);
        }
      }
    }
    return achados;
  }

  /// Mesma lista de documentos, na mesma ordem. Usado para saber se a
  /// sugestão precisa ser refeita.
  static bool mesmosDocumentos(List<String> a, List<String> b) =>
      listEquals(a, b);

  static bool _somenteDigitos(String s) =>
      s.codeUnits.every((c) => c >= 48 && c <= 57);

  static bool _todosIguais(String s) =>
      s.codeUnits.every((c) => c == s.codeUnits.first);

  static List<int> _digitos(String s) => [for (final c in s.codeUnits) c - 48];
}
