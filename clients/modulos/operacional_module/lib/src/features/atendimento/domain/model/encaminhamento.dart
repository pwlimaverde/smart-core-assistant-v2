import 'package:meta/meta.dart';

/// Destinos por encaminhamento, o mesmo limite do WhatsApp. O servidor confere
/// de novo.
const maximoDeDestinos = 5;

/// Limite de caracteres da legenda no WhatsApp.
const maximoDaLegenda = 1024;

/// Atendimento em aberto que pode receber a mídia.
///
/// Nome, telefone e foto são dado pessoal: exibir, nunca logar.
@immutable
final class DestinoDeEncaminhamento {
  final int atendimentoId;
  final String nome;
  final String telefone;
  final String fotoUrl;
  final String status;
  final String atendente;

  const DestinoDeEncaminhamento({
    required this.atendimentoId,
    this.nome = '',
    this.telefone = '',
    this.fotoUrl = '',
    this.status = '',
    this.atendente = '',
  });

  String get nomeParaExibir => nome.isNotEmpty
      ? nome
      : telefone.isNotEmpty
      ? telefone
      : 'Atendimento #$atendimentoId';

  /// Telefone (quando não é o próprio título), situação e responsável.
  String get detalhes => [
    if (nome.isNotEmpty && telefone.isNotEmpty) telefone,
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

  /// Mensagem criada no atendimento de destino; 0 quando recusado.
  final int mensagemId;

  /// Por que foi recusado, pronto para a tela.
  final String motivo;

  const ResultadoDoEncaminhamento({
    required this.atendimentoId,
    required this.aceito,
    this.mensagemId = 0,
    this.motivo = '',
  });
}
