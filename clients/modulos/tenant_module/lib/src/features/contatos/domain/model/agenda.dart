import 'package:meta/meta.dart';

import 'importacao.dart';

/// B3 (plano 44) — uma conexão vista pela agenda do celular.
@immutable
class ConexaoComAgenda {
  final int id;
  final String nome;
  final bool conectada;

  /// O provedor lê a agenda (capacidade `agenda`; a Cloud API não tem).
  final bool disponivel;

  /// Conectada, com agenda e sem resposta à pergunta do pareamento.
  final bool perguntaPendente;

  /// Respondeu "Sim" e nenhum lote desta conexão foi aplicado.
  final bool sincronizacaoPendente;

  const ConexaoComAgenda({
    required this.id,
    required this.nome,
    required this.conectada,
    required this.disponivel,
    this.perguntaPendente = false,
    this.sincronizacaoPendente = false,
  });
}

/// A prévia ou a confirmação da sincronização da agenda.
@immutable
class ResultadoSincronizacaoAgenda {
  final bool simulacao;
  final bool aplicado;
  final ContagensImportacao contagens;
  final int importacaoId;

  const ResultadoSincronizacaoAgenda({
    required this.simulacao,
    required this.aplicado,
    required this.contagens,
    this.importacaoId = 0,
  });
}

/// A contagem do polling depois do pareamento (B-D12).
@immutable
class ContagemAgenda {
  final int comNomeDaAgenda;
  final int total;

  const ContagemAgenda({required this.comNomeDaAgenda, required this.total});
}
