import 'correcoes_seguras.dart';

/// Uma troca de palavra a fazer: o trecho `inicio..fim` do texto vira [nova].
typedef TrocaDePalavra = ({int inicio, int fim, String original, String nova});

/// Letras, com sinais só nas pontas: `(nao)`, `*voce*`, `amanha.`. Link, e-mail,
/// palavra com número ou hífen não casam e ficam como estão.
final _palavraSolta = RegExp(
  r'''^(["'“(*_~]*)(\p{L}+)[)"'”*_~.,;:!?…]*$''',
  unicode: true,
);
final _espaco = RegExp(r'\s');

/// A correção da palavra que termina em [posicao], ou `null` se não há o que
/// mudar. Além da lista fechada, põe maiúscula no começo da mensagem.
///
/// [ignoradas] traz, em minúsculas, as palavras que a pessoa já recusou.
TrocaDePalavra? corrigirPalavraAntesDe(
  String texto,
  int posicao, {
  Set<String> ignoradas = const {},
}) {
  final antes = texto.substring(0, posicao);
  final inicioDoTrecho = antes.lastIndexOf(_espaco) + 1;
  final achado = _palavraSolta.firstMatch(antes.substring(inicioDoTrecho));
  if (achado == null) return null;
  final palavra = achado.group(2)!;
  final minuscula = palavra.toLowerCase();
  if (ignoradas.contains(minuscula)) return null;

  var nova = palavra;
  if (correcoesSeguras[minuscula] case final certa?) {
    // "NaO" não é uma caixa que se saiba manter: fica como está.
    if (palavra == minuscula) {
      nova = certa;
    } else if (palavra == _capitalizada(minuscula)) {
      nova = _capitalizada(certa);
    } else if (palavra == palavra.toUpperCase()) {
      nova = certa.toUpperCase();
    }
  }
  if (palavra == minuscula &&
      antes.substring(0, inicioDoTrecho).trim().isEmpty) {
    nova = _capitalizada(nova);
  }
  if (nova == palavra) return null;
  final inicio = inicioDoTrecho + achado.group(1)!.length;
  return (
    inicio: inicio,
    fim: inicio + palavra.length,
    original: palavra,
    nova: nova,
  );
}

String _capitalizada(String palavra) =>
    palavra.substring(0, 1).toUpperCase() + palavra.substring(1);
