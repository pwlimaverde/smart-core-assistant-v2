import 'package:meta/meta.dart';

import 'atendimento_resumo.dart' show empresaComFinal;

/// Destinos por encaminhamento, o mesmo limite do WhatsApp. O servidor confere
/// de novo.
const maximoDeDestinos = 5;

/// Mensagens por encaminhamento. O servidor confere de novo.
const maximoDeMensagens = 30;

/// Limite de caracteres da legenda no WhatsApp.
const maximoDaLegenda = 1024;

/// Atendimento em aberto que pode receber as mensagens.
///
/// Nome, telefone e foto são dado pessoal: exibir, nunca logar.
@immutable
final class DestinoDeEncaminhamento {
  final int atendimentoId;
  final String nome;
  final String telefone;

  /// F2 (plano 47) — a empresa principal do contato; vazia sem vínculo.
  final String empresa;

  /// F3 — o contato tem mais de um número; [telefone] é o desta conversa.
  final bool variosNumeros;
  final String fotoUrl;
  final String status;
  final String atendente;

  const DestinoDeEncaminhamento({
    required this.atendimentoId,
    this.nome = '',
    this.telefone = '',
    this.empresa = '',
    this.variosNumeros = false,
    this.fotoUrl = '',
    this.status = '',
    this.atendente = '',
  });

  String get nomeParaExibir => nome.isNotEmpty
      ? nome
      : telefone.isNotEmpty
      ? telefone
      : 'Atendimento #$atendimentoId';

  /// Empresa (sem ela, o telefone, quando não é o próprio título), situação e
  /// responsável.
  String get detalhes => [
    if (empresa.isNotEmpty)
      empresaComFinal(empresa, telefone, variosNumeros)
    else if (nome.isNotEmpty)
      telefone,
    switch (status) {
      'fila' => 'Na fila',
      'em_atendimento' => 'Em atendimento',
      'pendencia' => 'Pendência',
      _ => '',
    },
    atendente,
  ].where((parte) => parte.isNotEmpty).join(' · ');

  @override
  bool operator ==(Object other) =>
      other is DestinoDeEncaminhamento && other.atendimentoId == atendimentoId;

  @override
  int get hashCode => atendimentoId.hashCode;
}

/// O que o servidor fez com um destino.
@immutable
final class ResultadoDoEncaminhamento {
  final int atendimentoId;
  final bool aceito;

  /// Mensagens criadas no atendimento de destino, na ordem de saída; vazio
  /// quando recusado.
  final List<int> mensagemIds;

  /// Por que foi recusado, pronto para a tela.
  final String motivo;

  const ResultadoDoEncaminhamento({
    required this.atendimentoId,
    required this.aceito,
    this.mensagemIds = const [],
    this.motivo = '',
  });
}
