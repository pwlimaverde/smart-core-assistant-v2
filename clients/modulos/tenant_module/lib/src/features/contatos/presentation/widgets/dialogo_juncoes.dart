import 'package:dependencies_module/dependencies_module.dart';

import '../../domain/model/uniao.dart';
import '../../domain/services/juncao_de_contatos.dart';
import 'dialogo_juntar.dart' show dataCurta;

/// F5 (plano 47) — "Junções": as recentes, com "Desfazer" e o prazo.
/// `true` = alguma foi desfeita.
Future<bool> abrirJuncoes(BuildContext context, JuncaoDeContatos juncao) async {
  var mudou = false;
  await showDialog<void>(
    context: context,
    builder: (_) =>
        DialogoJuncoes(juncao: juncao, aoDesfazer: () => mudou = true),
  );
  return mudou;
}

/// Público para o widget test.
class DialogoJuncoes extends StatefulWidget {
  final JuncaoDeContatos juncao;
  final VoidCallback aoDesfazer;

  const DialogoJuncoes({
    super.key,
    required this.juncao,
    required this.aoDesfazer,
  });

  @override
  State<DialogoJuncoes> createState() => _DialogoJuncoesState();
}

class _DialogoJuncoesState extends State<DialogoJuncoes> {
  List<UniaoFeita>? _juncoes;

  /// O que a última ação respondeu: o resultado do desfazer ou a recusa.
  String? _aviso;
  bool _desfazendo = false;

  @override
  void initState() {
    super.initState();
    _carregar();
  }

  Future<void> _carregar() async {
    final res = await widget.juncao.listar();
    if (!mounted) return;
    setState(() {
      switch (res) {
        case Success(:final value):
          _juncoes = value;
        case Failure(:final error):
          _juncoes ??= const [];
          _aviso = error.message;
      }
    });
  }

  Future<void> _desfazer(UniaoFeita u) async {
    final confirmou = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text('Desfazer junção'),
        content: Text(
          'Separar "${u.unidoNome}" de "${u.principalNome}"? Números, e-mails, '
          'empresas e conversas voltam para quem eram. O que foi editado no '
          'cadastro depois da junção fica como está.',
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: const Text('Cancelar'),
          ),
          FilledButton(
            key: const ValueKey('confirmar-desfazer-juncao'),
            onPressed: () => Navigator.of(ctx).pop(true),
            child: const Text('Desfazer'),
          ),
        ],
      ),
    );
    if (confirmou != true || !mounted) return;
    setState(() {
      _desfazendo = true;
      _aviso = null;
    });
    final res = await widget.juncao.desfazer(u.id);
    if (res case Success()) widget.aoDesfazer();
    if (!mounted) return;
    setState(() {
      _desfazendo = false;
      switch (res) {
        case Success(:final value):
          final ficaram = [
            for (final c in value.camposMantidos) nomesDosCamposDaUniao[c] ?? c,
          ];
          _aviso =
              'Junção desfeita.'
              '${ficaram.isEmpty ? '' : ' Editados depois da junção, ficaram como estão em "${u.principalNome}": ${ficaram.join(', ')}.'}';
        case Failure(:final error):
          _aviso = error.message;
      }
    });
    await _carregar();
  }

  @override
  Widget build(BuildContext context) =>
      PopScope(canPop: !_desfazendo, child: _janela(context));

  Widget _janela(BuildContext context) => AlertDialog(
    title: const Text('Junções'),
    content: SizedBox(
      width: 560,
      height: 420,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (_aviso != null) ...[
            Text(_aviso!, key: const ValueKey('aviso-das-juncoes')),
            const SizedBox(height: AppSpacing.sm),
          ],
          Expanded(child: _lista(context)),
        ],
      ),
    ),
    actions: [
      TextButton(
        onPressed: _desfazendo ? null : () => Navigator.of(context).pop(),
        child: const Text('Fechar'),
      ),
    ],
  );

  Widget _lista(BuildContext context) {
    final juncoes = _juncoes;
    if (juncoes == null) {
      return const Center(child: CircularProgressIndicator());
    }
    if (juncoes.isEmpty) return const Text('Nenhuma junção ainda.');
    return ListView.separated(
      itemCount: juncoes.length,
      separatorBuilder: (_, _) => const Divider(height: 1),
      itemBuilder: (_, i) {
        final u = juncoes[i];
        final situacao = u.desfeita
            ? 'Desfeita'
            : u.podeDesfazer
            ? 'Pode ser desfeita até ${dataCurta(u.expiraEm)}'
            : 'Não pode mais ser desfeita';
        return ListTile(
          key: ValueKey('juncao-${u.id}'),
          contentPadding: EdgeInsets.zero,
          title: Text('${u.unidoNome} em ${u.principalNome}'),
          subtitle: Text(
            [
              dataCurta(u.criadoEm),
              if (u.feitaPor.isNotEmpty) u.feitaPor,
              'conversas: ${u.conversas}',
              situacao,
            ].join(' · '),
          ),
          trailing: TextButton(
            key: ValueKey('desfazer-juncao-${u.id}'),
            onPressed: u.podeDesfazer && !_desfazendo
                ? () => _desfazer(u)
                : null,
            child: const Text('Desfazer'),
          ),
        );
      },
    );
  }
}
