import 'package:dependencies_module/dependencies_module.dart';

import '../../../../shared/permissoes.dart';
import '../../domain/errors/contatos_errors.dart';
import '../../domain/model/uniao.dart';
import '../../domain/parameters/contatos_parameters.dart';
import '../../domain/services/juncao_de_contatos.dart';

/// F5 (plano 47) — a junção, quando a sessão pode usá-la
/// (`operacional:admin`). `null` = a tela não oferece.
JuncaoDeContatos? juncaoDaSessao() =>
    GetIt.instance.isRegistered<JuncaoDeContatos>() &&
        sessaoPodeAlterar('/tenant/contatos/juntar')
    ? inject<JuncaoDeContatos>()
    : null;

/// Mostra a prévia e, confirmada, junta os dois. `true` = juntou.
Future<bool> abrirJuncao(
  BuildContext context,
  JuncaoDeContatos juncao, {
  required int contatoA,
  required int contatoB,
}) async {
  final messenger = ScaffoldMessenger.of(context);
  final feita = await showDialog<ResultadoDaUniao>(
    context: context,
    builder: (_) =>
        DialogoJuntar(juncao: juncao, contatoA: contatoA, contatoB: contatoB),
  );
  if (feita == null) return false;
  messenger.showSnackBar(
    SnackBar(
      content: Text(
        'Contatos juntados. Conversas que mudaram de lugar: '
        '${feita.conversas}. Para desfazer, abra "Junções".',
      ),
    ),
  );
  return true;
}

/// Público para o widget test.
class DialogoJuntar extends StatefulWidget {
  final JuncaoDeContatos juncao;
  final int contatoA;
  final int contatoB;

  const DialogoJuntar({
    super.key,
    required this.juncao,
    required this.contatoA,
    required this.contatoB,
  });

  @override
  State<DialogoJuntar> createState() => _DialogoJuntarState();
}

class _DialogoJuntarState extends State<DialogoJuntar> {
  PreviaDaUniao? _previa;
  String? _erro;
  bool _ocupado = true;

  /// Enviado ao servidor: fechar agora pareceria cancelar, e não cancela.
  bool _gravando = false;

  /// Os conflitos em que vale o valor do contato que sai.
  final _doUnido = <String>{};

  @override
  void initState() {
    super.initState();
    _sugerir();
  }

  /// O principal sugerido é o cadastro mais antigo: é nele que está o
  /// histórico que a equipe já conhece.
  Future<void> _sugerir() async {
    await _prever(widget.contatoA, widget.contatoB);
    final p = _previa;
    if (mounted &&
        p != null &&
        p.unido.criadoEm.isBefore(p.principal.criadoEm)) {
      await _prever(p.unido.id, p.principal.id);
    }
  }

  /// Os valores e o resumo dependem de quem fica: trocar pede outra prévia.
  Future<void> _prever(int principalId, int unidoId, {String? aviso}) async {
    setState(() {
      _ocupado = true;
      _erro = aviso;
    });
    final res = await widget.juncao.prever(
      principalId: principalId,
      unidoId: unidoId,
    );
    if (!mounted) return;
    setState(() {
      _ocupado = false;
      _doUnido.clear();
      switch (res) {
        case Success(:final value):
          _previa = value;
        case Failure(:final error):
          _previa = null;
          _erro = error.message;
      }
    });
  }

  Future<void> _juntar(PreviaDaUniao p) async {
    setState(() {
      _ocupado = true;
      _gravando = true;
      _erro = null;
    });
    final res = await widget.juncao.juntar(
      JuntarContatosParameters(
        principalId: p.principal.id,
        unidoId: p.unido.id,
        camposDoUnido: _doUnido.toList(),
        resumo: p.resumo,
      ),
    );
    if (!mounted) return;
    setState(() => _gravando = false);
    switch (res) {
      case Success(:final value):
        Navigator.of(context).pop(value);
      // Algo mudou desde a prévia: mostra a situação nova antes de insistir.
      case Failure(error: ContatoEmConflito(:final message)):
        await _prever(p.principal.id, p.unido.id, aviso: message);
      case Failure(:final error):
        setState(() {
          _ocupado = false;
          _erro = error.message;
        });
    }
  }

  @override
  Widget build(BuildContext context) =>
      PopScope(canPop: !_gravando, child: _janela(context));

  Widget _janela(BuildContext context) {
    final p = _previa;
    return AlertDialog(
      title: const Text('Juntar contatos'),
      content: SizedBox(
        width: 480,
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (_erro != null) ...[
                Text(
                  _erro!,
                  key: const ValueKey('erro-da-juncao'),
                  style: TextStyle(color: context.colors.danger),
                ),
                const SizedBox(height: AppSpacing.md),
              ],
              if (p == null && _ocupado)
                const Center(child: CircularProgressIndicator()),
              if (p != null) ..._conteudo(context, p),
            ],
          ),
        ),
      ),
      actions: [
        TextButton(
          onPressed: _gravando ? null : () => Navigator.of(context).pop(),
          child: const Text('Cancelar'),
        ),
        if (p != null)
          FilledButton(
            key: const ValueKey('confirmar-juncao'),
            onPressed: _ocupado ? null : () => _juntar(p),
            child: Text(
              'Juntar em ${p.principal.exibicao}',
              overflow: TextOverflow.ellipsis,
            ),
          ),
      ],
    );
  }

  List<Widget> _conteudo(BuildContext context, PreviaDaUniao p) {
    final titulo = Theme.of(context).textTheme.titleSmall;
    final avisos = [
      if (p.unido.conversas > 0)
        'Conversas que passam para ${p.principal.exibicao}: '
            '${p.unido.conversas}'
            '${p.unido.conversasAbertas > 0 ? ' (${p.unido.conversasAbertas} em aberto)' : ''}. '
            'Cada uma continua respondendo pelo mesmo número.',
      if (p.principal.iaAtiva != p.unido.iaAtiva)
        'A IA está ligada em um e desligada no outro: depois de juntar, fica '
            'desligada.',
      if (p.principal.comNumeroIgnorado || p.unido.comNumeroIgnorado)
        'Há número na lista branca: ele continua ignorado, e os outros '
            'continuam atendidos.',
      'Dá para desfazer por 30 dias, em "Junções".',
    ];
    return [
      Text('Fica', style: titulo),
      _Pessoa(key: const ValueKey('juncao-principal'), contato: p.principal),
      Text('Sai, e o que é dele passa para o de cima', style: titulo),
      _Pessoa(key: const ValueKey('juncao-unido'), contato: p.unido),
      Align(
        alignment: Alignment.centerLeft,
        child: TextButton.icon(
          key: const ValueKey('trocar-principal'),
          icon: const Icon(Icons.swap_vert),
          label: const Text('Trocar quem fica'),
          onPressed: _ocupado
              ? null
              : () => _prever(p.unido.id, p.principal.id),
        ),
      ),
      for (final c in p.conflitos) ...[
        const SizedBox(height: AppSpacing.sm),
        Text(nomesDosCamposDaUniao[c.campo] ?? c.campo, style: titulo),
        const SizedBox(height: AppSpacing.xs),
        Wrap(
          spacing: AppSpacing.sm,
          runSpacing: AppSpacing.xs,
          children: [
            _opcao(c.campo, c.doPrincipal, doUnido: false),
            _opcao(c.campo, c.doUnido, doUnido: true),
          ],
        ),
      ],
      const SizedBox(height: AppSpacing.md),
      for (final a in avisos)
        Padding(
          padding: const EdgeInsets.only(bottom: AppSpacing.xs),
          child: Text(a, style: Theme.of(context).textTheme.bodySmall),
        ),
    ];
  }

  Widget _opcao(String campo, String valor, {required bool doUnido}) =>
      ChoiceChip(
        key: ValueKey('escolha-$campo-${doUnido ? 'unido' : 'principal'}'),
        label: Text(valor),
        selected: _doUnido.contains(campo) == doUnido,
        onSelected: _ocupado
            ? null
            : (_) => setState(
                () => doUnido ? _doUnido.add(campo) : _doUnido.remove(campo),
              ),
      );
}

class _Pessoa extends StatelessWidget {
  final PessoaDaUniao contato;

  const _Pessoa({super.key, required this.contato});

  @override
  Widget build(BuildContext context) => ListTile(
    contentPadding: EdgeInsets.zero,
    title: Text(contato.exibicao),
    subtitle: Text(
      [
        if (contato.telefone.isNotEmpty)
          contato.numeros > 1
              ? '${contato.telefone} +${contato.numeros - 1}'
              : contato.telefone,
        if (contato.empresa.isNotEmpty) contato.empresa,
        'cadastrado em ${dataCurta(contato.criadoEm)}',
      ].join(' · '),
    ),
  );
}

/// dd/mm/aaaa.
String dataCurta(DateTime d) =>
    '${d.day.toString().padLeft(2, '0')}/'
    '${d.month.toString().padLeft(2, '0')}/${d.year}';
