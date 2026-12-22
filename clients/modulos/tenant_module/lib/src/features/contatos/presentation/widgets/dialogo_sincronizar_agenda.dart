import 'dart:async';

import 'package:dependencies_module/dependencies_module.dart';

import '../../domain/model/agenda.dart';
import '../../domain/parameters/contatos_parameters.dart';
import '../../domain/services/agenda_do_celular.dart';

/// B-D13 (plano 44) — o limite da sincronização, dito na tela.
const textoDoLimiteDaAgenda =
    'Sincroniza com a agenda que o WhatsApp já enviou à conexão. Mudanças '
    'recentes no celular podem levar alguns minutos para aparecer.';

/// B3 — a pergunta do pareamento. `true` = "Sim, sincronizar"; `false` =
/// "Agora não"; `null` = fechou sem responder.
Future<bool?> perguntarSincronizarAgenda(BuildContext context) =>
    showDialog<bool>(
      context: context,
      barrierDismissible: false,
      builder: (ctx) => AlertDialog(
        title: const Text('Deseja sincronizar os contatos do celular?'),
        content: const Text(
          'O sistema traz os contatos da agenda que o WhatsApp sincronizou '
          'com esta conexão (só nome e número). Antes de gravar, você revisa '
          'uma prévia. Nada é apagado, e a IA dos contatos novos começa '
          'desligada.',
        ),
        actions: [
          TextButton(
            key: const ValueKey('agenda-agora-nao'),
            onPressed: () => Navigator.of(ctx).pop(false),
            child: const Text('Agora não'),
          ),
          FilledButton(
            key: const ValueKey('agenda-sim'),
            onPressed: () => Navigator.of(ctx).pop(true),
            child: const Text('Sim, sincronizar'),
          ),
        ],
      ),
    );

/// B3 — abre a sincronização da agenda. Devolve `true` quando um lote foi
/// aplicado (quem abriu recarrega a lista).
Future<bool> abrirSincronizacaoDaAgenda(
  BuildContext context, {
  required AgendaDoCelular agenda,
  required List<ConexaoComAgenda> conexoes,
  required String gatilho,
  bool aguardarAgenda = false,
}) async {
  final messenger = ScaffoldMessenger.of(context);
  final resultado = await showDialog<ResultadoSincronizacaoAgenda>(
    context: context,
    barrierDismissible: false,
    builder: (_) => DialogoSincronizarAgenda(
      agenda: agenda,
      conexoes: conexoes,
      gatilho: gatilho,
      aguardarAgenda: aguardarAgenda,
    ),
  );
  if (resultado == null) return false;
  final c = resultado.contagens;
  messenger.showSnackBar(
    SnackBar(
      content: Text(
        'Sincronização concluída: ${c.novos} novos, '
        '${c.nomesAAtualizar} nomes atualizados.',
      ),
    ),
  );
  return true;
}

/// O diálogo, público para o widget test.
///
/// Passos: escolher a conexão (quando há mais de uma), esperar a agenda
/// chegar (só logo após o pareamento, B-D12), prévia com as contagens e as
/// opções, e a confirmação com o número exato.
class DialogoSincronizarAgenda extends StatefulWidget {
  final AgendaDoCelular agenda;
  final List<ConexaoComAgenda> conexoes;
  final String gatilho;
  final bool aguardarAgenda;

  /// Intervalo do polling da contagem (B-D12: 5 s).
  final Duration intervalo;

  /// Teto da espera (B-D12: 3 min).
  final Duration limite;

  const DialogoSincronizarAgenda({
    super.key,
    required this.agenda,
    required this.conexoes,
    required this.gatilho,
    this.aguardarAgenda = false,
    this.intervalo = const Duration(seconds: 5),
    this.limite = const Duration(minutes: 3),
  });

  @override
  State<DialogoSincronizarAgenda> createState() =>
      _DialogoSincronizarAgendaState();
}

enum _Passo { escolher, aguardando, semAgenda, previa }

class _DialogoSincronizarAgendaState extends State<DialogoSincronizarAgenda> {
  ConexaoComAgenda? _conexao;
  _Passo _passo = _Passo.escolher;
  ResultadoSincronizacaoAgenda? _previa;
  String? _erro;
  bool _trabalhando = false;
  bool _contagemMudou = false;
  bool _iaAtiva = false;
  bool _naoRenomearDeClientes = false;

  Timer? _poll;
  DateTime? _inicioDaEspera;
  int? _ultimaContagem;

  @override
  void initState() {
    super.initState();
    if (widget.conexoes.length == 1) {
      final unica = widget.conexoes.single;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _escolher(unica);
      });
    }
  }

  @override
  void dispose() {
    _poll?.cancel();
    super.dispose();
  }

  void _escolher(ConexaoComAgenda conexao) {
    setState(() {
      _conexao = conexao;
      _passo = widget.aguardarAgenda ? _Passo.aguardando : _Passo.previa;
    });
    if (widget.aguardarAgenda) {
      _inicioDaEspera = DateTime.now();
      unawaited(_consultarContagem());
      _poll = Timer.periodic(widget.intervalo, (_) => _consultarContagem());
    } else {
      unawaited(_simular());
    }
  }

  /// B-D12 — a agenda está pronta quando a contagem é maior que zero e duas
  /// leituras seguidas são iguais. No teto, com zero, explica e para.
  Future<void> _consultarContagem() async {
    final conexao = _conexao;
    if (conexao == null || _passo != _Passo.aguardando) return;
    final res = await widget.agenda.contar(conexao.id);
    if (!mounted || _passo != _Passo.aguardando) return;
    final agora = DateTime.now();
    final estourou =
        agora.difference(_inicioDaEspera ?? agora) >= widget.limite;
    final contagem = switch (res) {
      Success(:final value) => value.comNomeDaAgenda,
      Failure() => null,
    };
    final estavel =
        contagem != null && contagem > 0 && contagem == _ultimaContagem;
    _ultimaContagem = contagem ?? _ultimaContagem;
    if (estavel || (estourou && (_ultimaContagem ?? 0) > 0)) {
      _poll?.cancel();
      setState(() => _passo = _Passo.previa);
      unawaited(_simular());
      return;
    }
    if (estourou) {
      _poll?.cancel();
      setState(() => _passo = _Passo.semAgenda);
    }
  }

  SincronizarAgendaParameters _parametros({
    required bool simulacao,
    int esperado = 0,
  }) => SincronizarAgendaParameters(
    instanceId: _conexao!.id,
    simulacao: simulacao,
    esperado: esperado,
    gatilho: widget.gatilho,
    iaAtiva: _iaAtiva,
    naoRenomearDeClientes: _naoRenomearDeClientes,
  );

  /// As opções fazem parte da prévia: mudar uma refaz a contagem (B-D7).
  Future<void> _simular() async {
    setState(() => _trabalhando = true);
    final res = await widget.agenda.sincronizar(_parametros(simulacao: true));
    if (!mounted) return;
    setState(() {
      _trabalhando = false;
      switch (res) {
        case Success(:final value):
          _previa = value;
          _erro = null;
        case Failure(:final error):
          _erro = error.message;
      }
    });
  }

  Future<void> _confirmar() async {
    final previa = _previa;
    if (previa == null) return;
    setState(() => _trabalhando = true);
    final res = await widget.agenda.sincronizar(
      _parametros(simulacao: false, esperado: previa.contagens.aAplicar),
    );
    if (!mounted) return;
    switch (res) {
      case Success(:final value) when value.aplicado:
        Navigator.of(context).pop(value);
      case Success(:final value):
        setState(() {
          _trabalhando = false;
          _previa = value;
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
    final previa = _previa;
    final aAplicar = previa?.contagens.aAplicar ?? 0;
    final podeConfirmar =
        _passo == _Passo.previa && previa != null && _erro == null;
    return AlertDialog(
      title: const Text('Sincronizar contatos do celular'),
      content: SizedBox(
        width: 520,
        child: SingleChildScrollView(child: _conteudo(context)),
      ),
      actions: [
        TextButton(
          key: const ValueKey('fechar-agenda'),
          onPressed: _trabalhando ? null : () => Navigator.of(context).pop(),
          child: Text(podeConfirmar ? 'Cancelar' : 'Fechar'),
        ),
        if (podeConfirmar)
          FilledButton(
            key: const ValueKey('confirmar-agenda'),
            onPressed: _trabalhando ? null : _confirmar,
            child: Text(
              aAplicar == 0
                  ? 'Concluir sem alterações'
                  : aAplicar == 1
                  ? 'Sincronizar 1 contato'
                  : 'Sincronizar $aAplicar contatos',
            ),
          ),
      ],
    );
  }

  Widget _conteudo(BuildContext context) {
    final erro = _erro;
    if (erro != null) {
      return Text(erro, key: const ValueKey('erro-agenda'));
    }
    final estilo = Theme.of(context).textTheme.bodySmall;
    switch (_passo) {
      case _Passo.escolher:
        return Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            const Text('Escolha a conexão:'),
            const SizedBox(height: 8),
            for (final c in widget.conexoes)
              ListTile(
                key: ValueKey('conexao-agenda-${c.id}'),
                contentPadding: EdgeInsets.zero,
                leading: const Icon(Icons.phone_android),
                title: Text(c.nome),
                onTap: () => _escolher(c),
              ),
          ],
        );
      case _Passo.aguardando:
        return const Row(
          key: ValueKey('aguardando-agenda'),
          children: [
            SizedBox(
              width: 20,
              height: 20,
              child: CircularProgressIndicator(strokeWidth: 2),
            ),
            SizedBox(width: 12),
            Flexible(
              child: Text(
                'Aguardando a agenda do WhatsApp… isso pode levar alguns '
                'minutos.',
              ),
            ),
          ],
        );
      case _Passo.semAgenda:
        return const Text(
          'A agenda ainda não chegou do WhatsApp. Deixe o celular conectado à '
          'internet e tente de novo em alguns minutos pelo botão Sincronizar '
          'contatos.',
          key: ValueKey('agenda-nao-chegou'),
        );
      case _Passo.previa:
        final previa = _previa;
        if (previa == null) {
          return const Row(
            children: [
              SizedBox(
                width: 20,
                height: 20,
                child: CircularProgressIndicator(strokeWidth: 2),
              ),
              SizedBox(width: 12),
              Text('Lendo a agenda...'),
            ],
          );
        }
        return _previaDaAgenda(context, previa, estilo);
    }
  }

  Widget _previaDaAgenda(
    BuildContext context,
    ResultadoSincronizacaoAgenda previa,
    TextStyle? estilo,
  ) {
    final c = previa.contagens;
    return Column(
      key: const ValueKey('previa-agenda'),
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (_contagemMudou) ...[
          Text(
            'A contagem mudou enquanto você confirmava. Nada foi gravado; '
            'confira os números novos.',
            key: const ValueKey('agenda-contagem-mudou'),
            style: TextStyle(color: Theme.of(context).colorScheme.error),
          ),
          const SizedBox(height: 12),
        ],
        Text('Novos: ${c.novos}', key: const ValueKey('agenda-novos')),
        Text(
          'Com nome diferente (a atualizar): ${c.nomesAAtualizar}'
          '${c.nomesDeClientesAAtualizar > 0 ? ' (${c.nomesDeClientesAAtualizar} ligados a clientes)' : ''}',
        ),
        Text('Sem alteração: ${c.semAlteracao}'),
        if (c.excluidosAntes > 0) Text('Excluídos antes: ${c.excluidosAntes}'),
        if (c.naListaBranca > 0) Text('Na lista branca: ${c.naListaBranca}'),
        if (c.semTelefone > 0)
          Text(
            'Sem telefone: ${c.semTelefone} — o WhatsApp não informou o '
            'número destes contatos.',
            key: const ValueKey('agenda-sem-telefone'),
          ),
        if (c.soNomeDePerfil > 0)
          Text('Só nome de perfil (fora da agenda): ${c.soNomeDePerfil}'),
        if (c.gruposEOutros > 0) Text('Grupos e outros: ${c.gruposEOutros}'),
        if (c.acimaDoTeto > 0)
          Text(
            'Serão sincronizados ${c.aAplicar} agora; clique de novo para o '
            'restante (${c.acimaDoTeto}).',
            key: const ValueKey('agenda-acima-do-teto'),
            style: TextStyle(color: context.colors.warning),
          ),
        const SizedBox(height: 12),
        CheckboxListTile(
          key: const ValueKey('agenda-opcao-ia'),
          contentPadding: EdgeInsets.zero,
          dense: true,
          value: _iaAtiva,
          title: const Text('Ligar a IA para os contatos novos'),
          onChanged: _trabalhando
              ? null
              : (v) {
                  _iaAtiva = v ?? false;
                  unawaited(_simular());
                },
        ),
        CheckboxListTile(
          key: const ValueKey('agenda-opcao-nao-renomear'),
          contentPadding: EdgeInsets.zero,
          dense: true,
          value: _naoRenomearDeClientes,
          title: const Text(
            'Não atualizar nomes de contatos vinculados a clientes',
          ),
          onChanged: _trabalhando
              ? null
              : (v) {
                  _naoRenomearDeClientes = v ?? false;
                  unawaited(_simular());
                },
        ),
        const SizedBox(height: 8),
        Text(textoDoLimiteDaAgenda, style: estilo),
        const SizedBox(height: 4),
        Text(
          'Nada é apagado: contatos que sumiram da agenda continuam como estão. '
          'São dados de terceiros (nome e número); o tenant responde pela '
          'finalidade. Contatos criados podem ser desfeitos por 30 dias em '
          '"Importações".',
          style: estilo,
        ),
      ],
    );
  }
}
