import 'package:dependencies_module/dependencies_module.dart';

import '../../domain/model/contato.dart';
import '../../domain/model/resultado_lista_branca.dart';
import '../controllers/contatos_controllers.dart';

/// A2 (plano 44) — "Adicionar à lista branca" / "Retirar da lista branca".
///
/// Sempre em dois passos: o diálogo abre consultando o servidor (quantos
/// atendimentos abertos o contato tem) e só depois oferece a confirmação.
/// Adicionar é mais forte que desligar a IA — a conversa deixa de entrar no
/// sistema —, e o texto aponta o interruptor de IA como alternativa (A-D4).
Future<void> abrirListaBranca(
  BuildContext context,
  Contato item,
  ContatosController controller,
) async {
  final messenger = ScaffoldMessenger.of(context);
  final naLista = !item.naListaBranca;
  final alterou = await showDialog<bool>(
    context: context,
    barrierDismissible: false,
    builder: (_) => DialogoListaBranca(
      item: item,
      controller: controller,
      naLista: naLista,
    ),
  );
  if (alterou != true) return;
  messenger.showSnackBar(
    SnackBar(
      content: Text(
        naLista
            ? '${item.exibicao} foi adicionado à lista branca.'
            : '${item.exibicao} saiu da lista branca.',
      ),
    ),
  );
}

/// O diálogo em si, público para o widget test. Fecha com `true` quando o
/// servidor confirmou a mudança.
class DialogoListaBranca extends StatefulWidget {
  final Contato item;
  final ContatosController controller;

  /// O estado pedido: `true` = adicionar, `false` = retirar.
  final bool naLista;

  const DialogoListaBranca({
    super.key,
    required this.item,
    required this.controller,
    required this.naLista,
  });

  @override
  State<DialogoListaBranca> createState() => _DialogoListaBrancaState();
}

class _DialogoListaBrancaState extends State<DialogoListaBranca> {
  ResultadoListaBranca? _atual;
  String? _erro;
  bool _trabalhando = true;

  @override
  void initState() {
    super.initState();
    _simular();
  }

  Future<void> _simular() async {
    final res = await widget.controller.simularListaBranca(
      id: widget.item.id,
      naLista: widget.naLista,
    );
    if (!mounted) return;
    setState(() {
      _trabalhando = false;
      switch (res) {
        case Success(:final value):
          _atual = value;
        case Failure(:final error):
          _erro = error.message;
      }
    });
  }

  Future<void> _confirmar() async {
    setState(() => _trabalhando = true);
    final erro = await widget.controller.definirListaBranca(
      id: widget.item.id,
      naLista: widget.naLista,
    );
    if (!mounted) return;
    if (erro == null) {
      Navigator.of(context).pop(true);
      return;
    }
    setState(() {
      _trabalhando = false;
      _erro = erro.message;
    });
  }

  @override
  Widget build(BuildContext context) {
    final adicionar = widget.naLista;
    final atual = _atual;
    // Já está no estado pedido (outra pessoa mudou antes): nada a fazer.
    final jaNoEstado = atual != null && atual.naLista == widget.naLista;

    return AlertDialog(
      title: Text(
        adicionar ? 'Adicionar à lista branca' : 'Retirar da lista branca',
      ),
      content: SizedBox(
        width: 440,
        child: _conteudo(context, atual, jaNoEstado),
      ),
      actions: [
        if (_erro != null || jaNoEstado)
          TextButton(
            onPressed: () => Navigator.of(context).pop(),
            child: const Text('Fechar'),
          )
        else ...[
          TextButton(
            onPressed: _trabalhando ? null : () => Navigator.of(context).pop(),
            child: const Text('Cancelar'),
          ),
          FilledButton(
            key: const ValueKey('confirmar-lista-branca'),
            style: adicionar
                ? FilledButton.styleFrom(
                    backgroundColor: Theme.of(context).colorScheme.error,
                    foregroundColor: Theme.of(context).colorScheme.onError,
                  )
                : null,
            onPressed: _trabalhando || atual == null ? null : _confirmar,
            child: Text(adicionar ? 'Adicionar à lista branca' : 'Retirar'),
          ),
        ],
      ],
    );
  }

  Widget _conteudo(
    BuildContext context,
    ResultadoListaBranca? atual,
    bool jaNoEstado,
  ) {
    final erro = _erro;
    if (erro != null) {
      return Text(erro, key: const ValueKey('erro-lista-branca'));
    }
    if (atual == null) {
      return const Row(
        children: [
          SizedBox(
            width: 20,
            height: 20,
            child: CircularProgressIndicator(strokeWidth: 2),
          ),
          SizedBox(width: 12),
          Text('Consultando o contato...'),
        ],
      );
    }
    final nome = widget.item.exibicao;
    if (jaNoEstado) {
      return Text(
        widget.naLista
            ? '$nome já está na lista branca.'
            : '$nome já está fora da lista branca.',
        key: const ValueKey('lista-branca-ja-no-estado'),
      );
    }
    final abertos = atual.atendimentosAbertos;
    if (widget.naLista) {
      return Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            'As mensagens de $nome deixarão de entrar no sistema: não abre '
            'atendimento, a IA não responde e não há pesquisa.',
            key: const ValueKey('texto-lista-branca'),
          ),
          if (abertos > 0) ...[
            const SizedBox(height: 8),
            Text(
              abertos == 1
                  ? '1 atendimento aberto continua no quadro.'
                  : '$abertos atendimentos abertos continuam no quadro.',
              key: const ValueKey('abertos-lista-branca'),
            ),
          ],
          const SizedBox(height: 16),
          Text(
            'Para só calar a IA e continuar atendendo pelo sistema, use o '
            'interruptor IA na linha do contato.',
            style: Theme.of(context).textTheme.bodySmall,
          ),
        ],
      );
    }
    return Text(
      'As mensagens de $nome voltam a entrar no sistema, e a IA segue como '
      'estava antes (${widget.item.iaAtiva ? 'ligada' : 'desligada'}).',
      key: const ValueKey('texto-retirar-lista-branca'),
    );
  }
}
