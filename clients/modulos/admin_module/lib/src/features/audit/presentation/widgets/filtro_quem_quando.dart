import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

/// Períodos prontos da auditoria, no fuso de quem está olhando.
enum PeriodoAuditoria {
  tudo('Todo o período'),
  hoje('Hoje'),
  ontem('Ontem'),
  seteDias('Últimos 7 dias'),
  trintaDias('Últimos 30 dias'),
  escolher('Escolher datas…');

  const PeriodoAuditoria(this.rotulo);
  final String rotulo;

  /// Início (inclusive) e fim (exclusive) do período. Só o começo do dia conta:
  /// "últimos 7 dias" é hoje e os seis dias anteriores.
  (DateTime?, DateTime?) limites(DateTime agora) {
    DateTime dia(int deslocamento) =>
        DateTime(agora.year, agora.month, agora.day + deslocamento);
    return switch (this) {
      tudo || escolher => (null, null),
      hoje => (dia(0), dia(1)),
      ontem => (dia(-1), dia(0)),
      seteDias => (dia(-6), dia(1)),
      trintaDias => (dia(-29), dia(1)),
    };
  }
}

/// Quem agiu, por onde e quando: responde "o que o agente de X fez ontem".
@immutable
final class QuemQuando {
  const QuemQuando({
    this.userId,
    this.origem,
    this.periodo = PeriodoAuditoria.tudo,
    this.inicio,
    this.fim,
  });

  final int? userId;

  /// `mcp` = agente, `painel` = pessoa, nulo = os dois.
  final String? origem;
  final PeriodoAuditoria periodo;
  final DateTime? inicio;
  final DateTime? fim;

  QuemQuando comUsuario(int? id) => QuemQuando(
    userId: id,
    origem: origem,
    periodo: periodo,
    inicio: inicio,
    fim: fim,
  );

  QuemQuando comOrigem(String? nova) => QuemQuando(
    userId: userId,
    origem: nova,
    periodo: periodo,
    inicio: inicio,
    fim: fim,
  );

  QuemQuando comPeriodo(
    PeriodoAuditoria novo,
    DateTime? inicio,
    DateTime? fim,
  ) => QuemQuando(
    userId: userId,
    origem: origem,
    periodo: novo,
    inicio: inicio,
    fim: fim,
  );
}

/// Filtros de usuário, origem e período. Fica fora da página para poder ser
/// testado: ela importa `dart:js_interop`, que não carrega no `flutter test`.
class FiltroQuemQuando extends StatelessWidget {
  const FiltroQuemQuando({
    super.key,
    required this.valor,
    required this.onChanged,
    this.onSubmitted,
    this.agora = DateTime.now,
  });

  final QuemQuando valor;
  final ValueChanged<QuemQuando> onChanged;
  final VoidCallback? onSubmitted;

  /// Relógio, trocado no teste.
  final DateTime Function() agora;

  static InputDecoration _decoracao(String rotulo, {String? ajuda}) =>
      InputDecoration(
        labelText: rotulo,
        helperText: ajuda,
        border: const OutlineInputBorder(),
        contentPadding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
      );

  Future<void> _trocarPeriodo(
    BuildContext context,
    PeriodoAuditoria periodo,
  ) async {
    if (periodo != PeriodoAuditoria.escolher) {
      final (inicio, fim) = periodo.limites(agora());
      onChanged(valor.comPeriodo(periodo, inicio, fim));
      return;
    }
    // Avisa antes de abrir o calendário: se a pessoa desistir, a mudança de
    // volta refaz o campo, que senão ficaria preso em "Escolher datas…".
    onChanged(valor.comPeriodo(periodo, null, null));
    final hoje = agora();
    final faixa = await showDateRangePicker(
      context: context,
      firstDate: DateTime(2025),
      lastDate: hoje,
      currentDate: hoje,
    );
    if (faixa == null) {
      // Desistiu: volta para "todo o período", que é o que a tela mostra.
      onChanged(valor.comPeriodo(PeriodoAuditoria.tudo, null, null));
      return;
    }
    final ultimo = faixa.end;
    onChanged(
      valor.comPeriodo(
        periodo,
        faixa.start,
        // O último dia escolhido entra inteiro.
        DateTime(ultimo.year, ultimo.month, ultimo.day + 1),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Expanded(
          child: TextFormField(
            initialValue: valor.userId?.toString(),
            decoration: _decoracao(
              'ID do usuário',
              ajuda: 'O número da coluna Ator',
            ),
            keyboardType: TextInputType.number,
            inputFormatters: [
              FilteringTextInputFormatter.digitsOnly,
              LengthLimitingTextInputFormatter(9),
            ],
            onChanged: (texto) =>
                onChanged(valor.comUsuario(int.tryParse(texto))),
            onFieldSubmitted: (_) => onSubmitted?.call(),
          ),
        ),
        const SizedBox(width: 16),
        Expanded(
          child: DropdownButtonFormField<String?>(
            initialValue: valor.origem,
            isExpanded: true,
            decoration: _decoracao('Origem'),
            items: const [
              DropdownMenuItem(value: null, child: Text('Pessoas e agentes')),
              DropdownMenuItem(value: 'painel', child: Text('Só pessoas')),
              DropdownMenuItem(value: 'mcp', child: Text('Só agentes')),
            ],
            onChanged: (origem) => onChanged(valor.comOrigem(origem)),
          ),
        ),
        const SizedBox(width: 16),
        Expanded(
          child: DropdownButtonFormField<PeriodoAuditoria>(
            // A chave refaz o campo quando o período muda por fora dele (escolha
            // de datas cancelada).
            key: ValueKey(('periodo', valor.periodo, valor.inicio, valor.fim)),
            initialValue: valor.periodo,
            isExpanded: true,
            decoration: _decoracao('Período', ajuda: _datas()),
            items: [
              for (final p in PeriodoAuditoria.values)
                DropdownMenuItem(value: p, child: Text(p.rotulo)),
            ],
            onChanged: (p) {
              if (p != null) _trocarPeriodo(context, p);
            },
          ),
        ),
      ],
    );
  }

  String? _datas() {
    final (inicio, fim) = (valor.inicio, valor.fim);
    if (inicio == null || fim == null) return null;
    String texto(DateTime d) =>
        '${d.day.toString().padLeft(2, '0')}/'
        '${d.month.toString().padLeft(2, '0')}/${d.year}';
    final ultimo = DateTime(fim.year, fim.month, fim.day - 1);
    return ultimo == inicio
        ? texto(inicio)
        : '${texto(inicio)} a ${texto(ultimo)}';
  }
}
