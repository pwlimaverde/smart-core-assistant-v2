import 'package:meta/meta.dart';

/// Quem fala com o tenant pelo WhatsApp.
@immutable
class Contato {
  final int id;
  final String telefone;

  /// Nome cadastrado. Vazio quando o contato só existe porque mandou mensagem.
  final String nomeContato;

  /// Como a pessoa se identifica no WhatsApp — muitas vezes o único nome que
  /// se tem dela.
  final String nomePerfilWhatsapp;
  final String email;
  final bool ativo;
  final DateTime ultimaInteracao;
  final DateTime cadastradoEm;

  /// URL assinada do avatar no R2 (vale 1 h). Vazia quando não há foto: a
  /// lista mostra as iniciais.
  final String fotoUrl;

  /// F2/F3 — a IA responde a este contato? Desligada, ele não recebe resposta
  /// automática em nenhuma conversa; o operador atende normalmente.
  final bool iaAtiva;

  /// F4 — URL assinada (vale 1 h) da última imagem que o contato mandou.
  /// Vazia sem imagem ou sem permissão de ver aquela conversa.
  final String miniaturaUrl;

  const Contato({
    required this.id,
    required this.telefone,
    required this.nomeContato,
    required this.nomePerfilWhatsapp,
    required this.email,
    required this.ativo,
    required this.ultimaInteracao,
    required this.cadastradoEm,
    this.fotoUrl = '',
    this.iaAtiva = true,
    this.miniaturaUrl = '',
  });

  /// Cópia com a IA no estado pedido — a atualização otimista do interruptor.
  Contato comIa(bool iaAtiva) => Contato(
    id: id,
    telefone: telefone,
    nomeContato: nomeContato,
    nomePerfilWhatsapp: nomePerfilWhatsapp,
    email: email,
    ativo: ativo,
    ultimaInteracao: ultimaInteracao,
    cadastradoEm: cadastradoEm,
    fotoUrl: fotoUrl,
    iaAtiva: iaAtiva,
    miniaturaUrl: miniaturaUrl,
  );

  /// O melhor nome disponível, nesta ordem: cadastrado, perfil do WhatsApp,
  /// telefone. Nunca vazio — uma linha sem identificação nenhuma seria pior
  /// que o número cru.
  String get exibicao {
    if (nomeContato.trim().isNotEmpty) return nomeContato.trim();
    if (nomePerfilWhatsapp.trim().isNotEmpty) {
      return nomePerfilWhatsapp.trim();
    }
    return telefone.isEmpty ? 'Sem identificação' : telefone;
  }

  /// `true` quando só se conhece o número. Sinaliza o contato que entrou pelo
  /// WhatsApp e nunca foi cadastrado — é ele que o operador precisa completar.
  bool get semNome =>
      nomeContato.trim().isEmpty && nomePerfilWhatsapp.trim().isEmpty;
}
