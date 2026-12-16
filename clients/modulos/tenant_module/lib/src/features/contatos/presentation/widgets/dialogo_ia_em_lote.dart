import 'package:dependencies_module/dependencies_module.dart';

import '../../domain/model/resultado_ia_em_lote.dart';
import '../controllers/contatos_controllers.dart';

/// F6 — "Ativar IA de todos" / "Desativar IA de todos" da busca atual.
///
/// Sempre em dois passos: o diálogo abre contando (simulação) e só depois
/// oferece o botão com a contagem exata. Nunca é lote silencioso, nas duas
/// direções — ligar a IA para muitos contatos também muda o que eles recebem.
Future<void> abrirIaEmLote(
  BuildContext context,
  ContatosController controller, {
  required bool habilitado,
}) async {
  final messenger = ScaffoldMessenger.of(context);
  final alterados = await showDialog<int>(
    context: context,
    barrierDismissible: false,
    builder: (_) =>
        DialogoIaEmLote(controller: controller, habilitado: habilitado),
  );
  if (alterados == null || alterados == 0) return;
  messenger.showSnackBar(
    SnackBar(
      content: Text(
        'IA ${habilitado ? 'ligada' : 'desligada'} para '
        '${_contatos(alterados)}',
      ),
    ),
  );
}

String _contatos(int n) => n == 1 ? '1 contato' : '$n contatos';

/// O diálogo em si, público para o widget test.
///
/// Fecha devolvendo quantos contatos mudaram (o `SnackBar` é de quem abriu);
/// `null` quando a pessoa cancela ou fecha sem mudar nada.
class DialogoIaEmLote extends StatefulWidget {
  final ContatosController controller;
  final bool habilitado;

  const DialogoIaEmLote({
    super.key,
    required this.controller,
    required this.habilitado,
  });

  @override
  State<DialogoIaEmLote> createState() => _DialogoIaEmLoteState();
}

class _DialogoIaEmLoteState extends State<DialogoIaEmLote> {
  ResultadoIaEmLote? _contagem;
  String? _erro;
  bool _trabalhando = true;

  /// A contagem mudou entre a simulação e a confirmação: o texto avisa e o
  /// botão já traz o número novo.
  bool _contagemMudou = false;

  bool get _ligar => widget.habilitado;

  @override
  void initState() {
    super.initState();
    _simular();
  }

  Future<void> _simular() async {
    final res = await widget.controller.simularIaEmLote(
      habilitado: widget.habilitado,
    );
    if (!mounted) return;
    setState(() {
      _trabalhando = false;
      switch (res) {
        case Success(:final value):
          _contagem = value;
        case Failure(:final error):
          _erro = error.message;
      }
    });
  }

  Future<void> _confirmar() async {
    final contagem = _contagem;
    if (contagem == null) return;
    setState(() => _trabalhando = true);
    final res = await widget.controller.aplicarIaEmLote(
      habilitado: widget.habilitado,
      esperado: contagem.aAlterar,
    );
    if (!mounted) return;
    switch (res) {
      case Success(:final value) when value.aplicado:
        Navigator.of(context).pop(value.aAlterar);
      case Success(:final value):
        // Alguém mudou contatos no meio: nada foi alterado. Mostra o número
        // novo e pede a confirmação de novo.
        setState(() {
          _trabalhando = false;
          _contagem = value;
          _contagemMudou = true;
        });
      case Failure(:final error):
        setState(() {
          _trabalhando = false;
          _erro = error.message;
        });
    }
  }

  @override
  Widget build(BuildContext context) {
    final busca = widget.controller.busca;
    final titulo = _ligar
        ? (busca.isEmpty ? 'Ativar IA de todos' : 'Ativar IA desta busca')
        : (busca.isEmpty
              ? 'Desativar IA de todos'
              : 'Desativar IA desta busca');
    final contagem = _contagem;
    final nadaAMudar = contagem != null && contagem.aAlterar == 0;

    return AlertDialog(
      title: Text(titulo),
      content: SizedBox(
        width: 420,
        child: _conteudo(context, contagem, nadaAMudar),
      ),
      actions: [
        if (_erro != null || nadaAMudar)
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
            key: const ValueKey('confirmar-ia-em-lote'),
            style: _ligar
                ? null
                : FilledButton.styleFrom(
                    backgroundColor: Theme.of(context).colorScheme.error,
                    foregroundColor: Theme.of(context).colorScheme.onError,
                  ),
            // Desabilitado até a simulação voltar: confirmar sem ver o
            // número seria o lote silencioso que o diálogo existe para evitar.
            onPressed: _trabalhando || contagem == null ? null : _confirmar,
            child: Text(
              contagem == null
                  ? (_ligar ? 'Ligar a IA' : 'Desligar a IA')
                  : '${_ligar ? 'Ligar' : 'Desligar'} a IA de '
                        '${_contatos(contagem.aAlterar)}',
            ),
          ),
        ],
      ],
    );
  }

  Widget _conteudo(
    BuildContext context,
    ResultadoIaEmLote? contagem,
    bool nadaAMudar,
  ) {
    final erro = _erro;
    if (erro != null) {
      return Text(erro, key: const ValueKey('erro-ia-em-lote'));
    }
    if (contagem == null) {
      return const Row(
        children: [
          SizedBox(
            width: 20,
            height: 20,
            child: CircularProgressIndicator(strokeWidth: 2),
          ),
          SizedBox(width: 12),
          Text('Contando os contatos...'),
        ],
      );
    }
    final estado = _ligar ? 'ligada' : 'desligada';
    if (nadaAMudar) {
      return Text(
        'Nada a mudar: todos já estão com a IA $estado.',
        key: const ValueKey('nada-a-mudar'),
      );
    }
    final estilo = Theme.of(context).textTheme.bodyMedium;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (_contagemMudou) ...[
          Text(
            'A quantidade mudou enquanto você confirmava. Nada foi alterado; '
            'confira o número novo.',
            key: const ValueKey('contagem-mudou'),
            style: estilo?.copyWith(color: Theme.of(context).colorScheme.error),
          ),
          const SizedBox(height: 12),
        ],
        Text(
          '${_ligar ? 'Ligar' : 'Desligar'} a IA de '
          '${_contatos(contagem.aAlterar)}?',
          key: const ValueKey('resumo-ia-em-lote'),
          style: estilo?.copyWith(fontWeight: FontWeight.bold),
        ),
        if (contagem.jaNoEstado > 0) ...[
          const SizedBox(height: 8),
          Text(
            '${_contatos(contagem.jaNoEstado)} já '
            '${contagem.jaNoEstado == 1 ? 'está' : 'estão'} com a IA $estado.',
          ),
        ],
        if (contagem.ignoradosInativos > 0) ...[
          const SizedBox(height: 8),
          Text(
            '${contagem.ignoradosInativos} '
            '${contagem.ignoradosInativos == 1 ? 'inativo fica' : 'inativos ficam'} '
            'de fora.',
          ),
        ],
        if (contagem.naListaBranca > 0) ...[
          const SizedBox(height: 8),
          Text(
            '${contagem.naListaBranca} na lista branca '
            '${contagem.naListaBranca == 1 ? 'fica' : 'ficam'} de fora.',
            key: const ValueKey('lista-branca-de-fora'),
          ),
        ],
        const SizedBox(height: 16),
        Text(
          'Vale para os contatos que existem agora. Contatos novos seguem o '
          'padrão da Configuração avançada ("IA ligada em contatos novos"). '
          'Para calar a IA de um número inteiro, use a tela Conexões.',
          style: Theme.of(context).textTheme.bodySmall,
        ),
      ],
    );
  }
}
