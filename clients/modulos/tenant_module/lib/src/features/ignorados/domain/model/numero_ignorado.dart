import 'package:meta/meta.dart';

/// Um número que o sistema ignora.
///
/// A v1 chamava a lista de "whitelist", e o nome mentia: ela não libera
/// ninguém — ela IGNORA. Número que está nela não abre atendimento, não aciona a
/// IA e não recebe pesquisa de satisfação. Serve para o número da própria
/// equipe, o do contador, o do fornecedor que só manda boleto — conversas que
/// não são atendimento e que sujavam o quadro.
@immutable
class NumeroIgnorado {
  final int id;
  final String nome;
  final String telefone;

  /// Desligado continua na lista, mas volta a ser atendido. É como se desfaz a
  /// regra sem perder o registro de que ela existiu.
  final bool ativo;

  final DateTime criadoEm;

  /// URL assinada da foto do contato do número (validade de 1 h) — a mesma da
  /// lista de contatos. Vazia sem contato ou sem foto: a linha mostra as
  /// iniciais.
  final String fotoUrl;

  /// O contato de quem é a foto; 0 quando o número não tem contato.
  final int contatoId;

  const NumeroIgnorado({
    required this.id,
    required this.nome,
    required this.telefone,
    required this.ativo,
    required this.criadoEm,
    this.fotoUrl = '',
    this.contatoId = 0,
  });
}
