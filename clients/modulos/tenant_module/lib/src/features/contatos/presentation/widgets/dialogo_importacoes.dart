import 'package:dependencies_module/dependencies_module.dart';

import '../../domain/model/importacao.dart';
import '../controllers/contatos_controllers.dart';

/// D2 (plano 44) — "Importações": os lotes (arquivo e agenda do WhatsApp)
/// com o "Desfazer" de 30 dias. Desfazer apaga só os contatos que o lote
/// criou e que nunca conversaram, não são de cliente e não estão na lista
/// branca; nomes atualizados não voltam (o histórico fica).
Future<void> abrirImportacoes(
  BuildContext context,
  ContatosController controller,
) => showDialog<void>(
  context: context,
  builder: (_) => DialogoImportacoes(controller: controller),
);

/// Público para o widget test.
class DialogoImportacoes extends StatefulWidget {
  final ContatosController controller;

  const DialogoImportacoes({super.key, required this.controller});

  @override
  State<DialogoImportacoes> createState() => _DialogoImportacoesState();
}

class _DialogoImportacoesState extends State<DialogoImportacoes> {
  List<LoteDeImportacao>? _lotes;
  String? _erro;
  int? _desfazendo;

  @override
  void initState() {
    super.initState();
    _carregar();
  }

  Future<void> _carregar() async {
    final res = await widget.controller.listarImportacoes();
    if (!mounted) return;
    setState(() {
      switch (res) {
        case Success(:final value):
          _lotes = value;
          _erro = null;
        case Failure(:final error):
          _erro = error.message;
      }
    });
  }

  Future<void> _desfazer(LoteDeImportacao lote) async {
    final confirmou = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text('Desfazer importação'),
        content: Text(
          'Apagar os ${lote.removiveis} contatos criados por este lote que '
          'nunca conversaram, não são de cliente e não estão na lista branca'
          '${lote.numerosRemoviveis > 0 ? ', e tirar os ${lote.numerosRemoviveis} números que ele acrescentou a outros contatos' : ''}? '
          'Nomes atualizados não voltam.',
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: const Text('Cancelar'),
          ),
          FilledButton(
            key: const ValueKey('confirmar-desfazer'),
            onPressed: () => Navigator.of(ctx).pop(true),
            child: const Text('Desfazer'),
          ),
        ],
      ),
    );
    if (confirmou != true || !mounted) return;
    setState(() => _desfazendo = lote.id);
    final messenger = ScaffoldMessenger.of(context);
    final res = await widget.controller.desfazerImportacao(lote.id);
    if (!mounted) return;
    setState(() => _desfazendo = null);
    switch (res) {
      case Success(:final value):
        messenger.showSnackBar(
          SnackBar(
            content: Text(
              '${value.removidos} contatos removidos'
              '${value.numerosRemovidos > 0 ? ', números tirados: ${value.numerosRemovidos}' : ''}'
              '${value.mantidos > 0 ? '; ${value.mantidos} ficaram (já em uso)' : ''}.',
            ),
          ),
        );
        await _carregar();
      case Failure(:final error):
        messenger.showSnackBar(SnackBar(content: Text(error.message)));
    }
  }

  @override
  Widget build(BuildContext context) {
    return AlertDialog(
      title: const Text('Importações de contatos'),
      content: SizedBox(width: 560, height: 420, child: _conteudo(context)),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Fechar'),
        ),
      ],
    );
  }

  Widget _conteudo(BuildContext context) {
    final erro = _erro;
    if (erro != null) return Text(erro);
    final lotes = _lotes;
    if (lotes == null) {
      return const Center(child: CircularProgressIndicator());
    }
    if (lotes.isEmpty) {
      return const Text('Nenhuma importação ainda.');
    }
    final estilo = Theme.of(context).textTheme.bodySmall;
    return ListView.separated(
      itemCount: lotes.length,
      separatorBuilder: (_, _) => const Divider(height: 1),
      itemBuilder: (_, i) {
        final lote = lotes[i];
        final quando = lote.criadoEm;
        final data =
            '${quando.day.toString().padLeft(2, '0')}/'
            '${quando.month.toString().padLeft(2, '0')}/${quando.year}';
        final fonte = switch (lote.origem) {
          'agenda_whatsapp' =>
            lote.gatilho == 'pareamento'
                ? 'Agenda do WhatsApp (pareamento)'
                : 'Agenda do WhatsApp',
          _ => 'Arquivo',
        };
        final situacao = lote.desfeita
            ? 'Desfeita'
            : lote.soRenomeou
            ? 'Este lote só atualizou nomes'
            : lote.podeDesfazer
            ? '${lote.removiveis + lote.numerosRemoviveis} podem ser desfeitos'
            : 'Nada a desfazer';
        return ListTile(
          key: ValueKey('lote-${lote.id}'),
          contentPadding: EdgeInsets.zero,
          title: Text('$fonte · $data'),
          subtitle: Text(
            '${lote.criados} criados, ${lote.renomeados} nomes atualizados'
            '${lote.numeros > 0 ? ', ${lote.numeros} números acrescentados' : ''} · '
            '$situacao',
            style: estilo,
          ),
          trailing: TextButton(
            key: ValueKey('desfazer-${lote.id}'),
            onPressed: lote.podeDesfazer && _desfazendo == null
                ? () => _desfazer(lote)
                : null,
            child: const Text('Desfazer'),
          ),
        );
      },
    );
  }
}
