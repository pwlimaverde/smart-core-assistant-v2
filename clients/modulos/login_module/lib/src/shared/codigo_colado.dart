/// Extrai o código de convite ou de redefinição de senha de um texto colado.
///
/// O tenant entra só pelo app Windows (a web do tenant está fechada na borda),
/// e o app não abre links: a pessoa copia o código do e-mail e cola na tela.
/// Aceita o código puro e também um link antigo inteiro
/// (`…/aceitar-convite?token=…`), de e-mails enviados antes da mudança — nesse
/// caso vale o parâmetro `token`. Espaços e quebras de linha somem: cliente de
/// e-mail quebra código longo em várias linhas.
String extrairCodigo(String colado) {
  // Espaço sai antes de interpretar como link: um link antigo quebrado em
  // linhas pelo cliente de e-mail ainda tem de render o token inteiro.
  final texto = colado.replaceAll(RegExp(r'\s+'), '');
  if (texto.isEmpty) return '';
  final doLink = Uri.tryParse(texto)?.queryParameters['token'];
  if (doLink != null && doLink.isNotEmpty) return doLink;
  return texto;
}
